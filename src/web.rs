use std::{
    collections::{BTreeSet, VecDeque},
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, Method, StatusCode, header, uri::Authority},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use tokio::{
    net::TcpListener,
    sync::{Mutex, broadcast, mpsc, watch},
};

use crate::{
    ets_import,
    monitor::{Connection, Decoder, Event},
    project::{PlanningKind, Project, ProjectError},
    store::edit_project,
};

const HISTORY_LIMIT: usize = 300;
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct WebState {
    project: Arc<ProjectAccess>,
    feed: Feed,
    shutdown: watch::Receiver<bool>,
}

#[derive(Clone)]
struct Feed {
    history: Arc<Mutex<History>>,
    updates: broadcast::Sender<Arc<Event>>,
}

struct History {
    status: Arc<Event>,
    telegrams: VecDeque<Arc<Event>>,
    observed_groups: BTreeSet<u16>,
}

struct ProjectAccess {
    path: PathBuf,
    current: watch::Sender<Arc<Project>>,
    operation: Mutex<()>,
}

impl ProjectAccess {
    async fn refresh(&self) -> Result<Arc<Project>> {
        let _guard = self.operation.lock().await;
        let path = self.path.clone();
        let updated = Arc::new(tokio::task::spawn_blocking(move || Project::load(&path)).await??);
        self.current.send_replace(updated.clone());
        Ok(updated)
    }

    async fn edit(
        &self,
        edit: impl FnOnce(&mut Project) -> Result<(), ProjectError> + Send + 'static,
    ) -> Result<Arc<Project>> {
        let _guard = self.operation.lock().await;
        let path = self.path.clone();
        let updated =
            Arc::new(tokio::task::spawn_blocking(move || edit_project(&path, edit)).await??);
        self.current.send_replace(updated.clone());
        Ok(updated)
    }
}

impl Feed {
    fn new(status: Event) -> Self {
        let (updates, _) = broadcast::channel(HISTORY_LIMIT);
        Self {
            history: Arc::new(Mutex::new(History {
                status: Arc::new(status),
                telegrams: VecDeque::with_capacity(HISTORY_LIMIT),
                observed_groups: BTreeSet::new(),
            })),
            updates,
        }
    }

    async fn publish(&self, event: Event) {
        let mut history = self.history.lock().await;
        let event = Arc::new(event);
        if let Event::Telegram { telegram, .. } = &*event {
            if telegram.destination_kind == Some("group") {
                history.observed_groups.extend(telegram.destination_raw);
            }
            if history.telegrams.len() == HISTORY_LIMIT {
                history.telegrams.pop_front();
            }
            history.telegrams.push_back(event.clone());
        } else {
            history.status = event.clone();
        }
        let _ = self.updates.send(event);
    }

    async fn observed_groups(&self) -> BTreeSet<u16> {
        self.history.lock().await.observed_groups.clone()
    }

    async fn subscribe(&self) -> (Arc<Event>, Vec<Arc<Event>>, broadcast::Receiver<Arc<Event>>) {
        let history = self.history.lock().await;
        (
            history.status.clone(),
            history.telegrams.iter().cloned().collect(),
            self.updates.subscribe(),
        )
    }
}

pub async fn serve(
    listen: SocketAddr,
    path: PathBuf,
    project: Project,
    connection: Option<Connection>,
) -> Result<()> {
    ensure!(
        listen.ip().is_loopback(),
        "The web service requires a loopback address."
    );
    let listener = TcpListener::bind(listen)
        .await
        .context("Open local HTTP port")?;
    let (shutdown, stop) = watch::channel(false);
    let state = WebState {
        project: Arc::new(ProjectAccess {
            path,
            current: watch::Sender::new(Arc::new(project)),
            operation: Mutex::new(()),
        }),
        feed: Feed::new(if connection.is_some() {
            Event::Connecting
        } else {
            Event::Offline
        }),
        shutdown: stop.clone(),
    };
    let worker = connection.map(|connection| {
        tokio::spawn(collect(
            state.project.current.subscribe(),
            state.feed.clone(),
            connection,
            stop,
        ))
    });
    let app = Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../web/index.html")) }),
        )
        .route(
            "/app.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
                    include_str!("../web/app.css"),
                )
            }),
        )
        .route(
            "/app.js",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                    include_str!("../web/app.js"),
                )
            }),
        )
        .route("/api/project", get(project_json))
        .route(
            "/api/import/ets",
            post(import_ets).layer(DefaultBodyLimit::max(ets_import::MAX_ARCHIVE_SIZE)),
        )
        .route("/api/points", post(add_point))
        .route("/api/buttons", post(add_button))
        .route("/api/links", post(add_link))
        .route("/api/events", get(events))
        .layer(middleware::from_fn(local_requests))
        .with_state(state);

    println!("Planner available at http://{}", listener.local_addr()?);
    let graceful_shutdown = shutdown.clone();
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = graceful_shutdown.send(true);
        })
        .await;
    let _ = shutdown.send(true);
    if let Some(worker) = worker {
        worker.await.context("Monitor task failed")??;
    }
    result.context("Local web service")
}

async fn collect(
    mut project: watch::Receiver<Arc<Project>>,
    feed: Feed,
    connection: Connection,
    stop: watch::Receiver<bool>,
) -> Result<()> {
    let mut decoder = Decoder::new(Some(&project.borrow_and_update()))?;
    let (send, mut receive) = mpsc::channel(128);
    let transport = tokio::spawn(connection.run(send, stop));
    while let Some(event) = receive.recv().await {
        if project.has_changed().unwrap_or(false) {
            decoder = Decoder::new(Some(&project.borrow_and_update()))?;
        }
        feed.publish(decoder.event(event)).await;
    }
    if let Err(error) = transport.await? {
        feed.publish(Event::Disconnected {
            error: error.to_string(),
        })
        .await;
        return Err(error.into());
    }
    Ok(())
}

async fn local_requests(request: Request, next: Next) -> Response {
    let allowed = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<Authority>().ok())
        .is_some_and(|authority| {
            authority.host().eq_ignore_ascii_case("localhost")
                || authority
                    .host()
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
    if !allowed || (request.method() == Method::POST && !same_origin(request.headers())) {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(request).await
}

type ProjectResponse = Result<Json<serde_json::Value>, ApiError>;

struct ApiError(anyhow::Error);

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        Self(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = if self.0.downcast_ref::<ProjectError>().is_some() {
            StatusCode::UNPROCESSABLE_ENTITY
        } else if self
            .0
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::Interrupted)
        {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        (
            status,
            Json(serde_json::json!({"error": self.0.to_string()})),
        )
            .into_response()
    }
}

async fn project_json(State(state): State<WebState>) -> ProjectResponse {
    let project = state.project.refresh().await?;
    Ok(Json(serde_json::json!(&*project)))
}

async fn import_ets(archive: Bytes) -> Response {
    let converted = tokio::task::spawn_blocking(move || -> Result<_> {
        let imported = ets_import::read_project_bytes(&archive)?;
        Ok(serde_json::json!({
            "yaml": serde_yaml_ng::to_string(&imported.project)?,
            "report": imported.report,
        }))
    })
    .await;
    match converted {
        Ok(Ok(data)) => ([(header::CACHE_CONTROL, "no-store")], Json(data)).into_response(),
        Ok(Err(error)) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"error": format!("{error:#}")})),
        )
            .into_response(),
        Err(error) => ApiError(error.into()).into_response(),
    }
}

#[derive(Deserialize)]
struct AddPoint {
    name: String,
    kind: PlanningKind,
}

async fn add_point(State(state): State<WebState>, Json(input): Json<AddPoint>) -> ProjectResponse {
    let project = state
        .project
        .edit(move |project| project.add_point(&input.name, input.kind))
        .await?;
    Ok(Json(serde_json::json!(&*project)))
}

#[derive(Deserialize)]
struct AddButton {
    switch_id: String,
}

async fn add_button(
    State(state): State<WebState>,
    Json(input): Json<AddButton>,
) -> ProjectResponse {
    let project = state
        .project
        .edit(move |project| project.add_button(&input.switch_id))
        .await?;
    Ok(Json(serde_json::json!(&*project)))
}

#[derive(Deserialize)]
struct AddLink {
    switch_id: String,
    actuator_id: String,
}

async fn add_link(State(state): State<WebState>, Json(input): Json<AddLink>) -> ProjectResponse {
    let observed = state.feed.observed_groups().await;
    let project = state
        .project
        .edit(move |project| project.connect(&input.switch_id, &input.actuator_id, &observed))
        .await?;
    Ok(Json(serde_json::json!(&*project)))
}

async fn events(
    State(state): State<WebState>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    upgrade.on_upgrade(move |socket| stream(socket, state.feed, state.shutdown))
}

fn same_origin(headers: &HeaderMap) -> bool {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());
    host.is_some_and(|host| origin == Some(format!("http://{host}").as_str()))
}

async fn stream(mut socket: WebSocket, feed: Feed, mut shutdown: watch::Receiver<bool>) {
    let (status, history, mut updates) = feed.subscribe().await;
    if !send(&mut socket, &*status).await {
        return;
    }
    for event in history {
        if *shutdown.borrow() || !send(&mut socket, &*event).await {
            return;
        }
    }
    loop {
        if *shutdown.borrow() {
            return;
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            input = socket.recv() => match input {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return,
                _ => {}
            },
            event = updates.recv() => match event {
                Ok(event) => {
                    if !send(&mut socket, &*event).await {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(count)) => {
                    let gap = serde_json::json!({"type": "gap", "count": count});
                    if !send(&mut socket, &gap).await {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

async fn send(socket: &mut WebSocket, value: &impl serde::Serialize) -> bool {
    let Ok(value) = serde_json::to_string(value) else {
        return false;
    };
    matches!(
        tokio::time::timeout(SEND_TIMEOUT, socket.send(Message::Text(value.into()))).await,
        Ok(Ok(()))
    )
}
