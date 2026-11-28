const el = (id) => document.getElementById(id);
const nodes = {
  project: el("project-name"),
  planner: el("planner"),
  board: document.querySelector(".planning-board"),
  plannerStatus: el("planner-status"),
  cancelSelection: el("cancel-selection"),
  switches: el("switch-list"),
  switchesEmpty: el("switches-empty"),
  actuators: el("actuator-list"),
  actuatorsEmpty: el("actuators-empty"),
  links: el("link-list"),
  linksEmpty: el("links-empty"),
  expert: el("expert-toggle"),
  groupsPanel: el("groups-panel"),
  monitorPanel: el("monitor-panel"),
  home: el("home-inventory"),
  homeCounts: el("home-counts"),
  inventoryRooms: el("inventory-room-list"),
  inventoryRoomsTitle: el("inventory-rooms-title"),
  inventoryBindings: el("inventory-binding-list"),
  inventoryBindingsTitle: el("inventory-bindings-title"),
  inventoryDevicesPanel: el("inventory-devices"),
  inventoryDevices: el("inventory-device-list"),
  inventoryDevicesTitle: el("inventory-devices-title"),
  inventorySearch: el("inventory-search"),
  inventoryEmpty: el("inventory-empty"),
  connection: el("connection"),
  schema: el("schema"),
  groups: el("group-list"),
  groupSearch: el("group-search"),
  groupsEmpty: el("groups-empty"),
  telegramSearch: el("telegram-search"),
  telegramCount: el("telegram-count"),
  telegramTable: el("telegram-table"),
  runs: el("telegram-rows"),
  monitorEmpty: el("monitor-empty"),
  streamGap: el("stream-gap"),
};
const pointForms = { switch: el("switch-form"), actuator: el("actuator-form") };
const time = new Intl.DateTimeFormat("de-AT", {
  hour: "2-digit", minute: "2-digit", second: "2-digit", fractionalSecondDigits: 3,
});
const limit = 300;
let groups = [];
let points = [];
let links = [];
let homeInventory = null;
let selectedEndpoint = null;
let draggedEndpoint = null;
let projectReady = false;
let saving = false;
let expert = false;
let planStatus = { message: "", detail: "", tone: "info" };
let connectionStatus = { message: "Verbindung wird geprüft", detail: "Verbindung wird geprüft", state: "connecting" };
let telegrams = [];
let received = [];
let renderQueued = false;
let missed = 0;

function textElement(tag, value) {
  const node = document.createElement(tag);
  node.textContent = value;
  return node;
}

function status(state, message, detail = message) {
  connectionStatus = { state, message, detail };
  nodes.connection.dataset.state = state;
  nodes.connection.textContent = expert ? detail : message;
}

function planningMessage(message, tone = "info", detail = message) {
  planStatus = { message, tone, detail };
  nodes.plannerStatus.dataset.tone = tone;
  nodes.plannerStatus.textContent = expert ? detail : message;
}

function toggleExpert() {
  expert = !expert;
  nodes.expert.setAttribute("aria-expanded", String(expert));
  nodes.groupsPanel.hidden = !expert;
  nodes.monitorPanel.hidden = !expert;
  renderInventory();
  nodes.links.classList.toggle("show-addresses", expert);
  for (const address of nodes.links.querySelectorAll(".link-address")) address.hidden = !expert;
  status(connectionStatus.state, connectionStatus.message, connectionStatus.detail);
  planningMessage(planStatus.message, planStatus.tone, planStatus.detail);
}

function updatePlanningControls() {
  for (const form of Object.values(pointForms)) {
    form.elements.name.disabled = !projectReady;
    form.querySelector("button").disabled = !projectReady || saving;
  }
  nodes.cancelSelection.hidden = !selectedEndpoint;
  nodes.cancelSelection.disabled = saving;
  const active = draggedEndpoint ?? selectedEndpoint;
  nodes.board.dataset.selecting = String(Boolean(active));
  for (const button of nodes.board.querySelectorAll(".add-key")) button.disabled = saving;
  for (const button of nodes.board.querySelectorAll(".point")) {
    button.setAttribute("aria-pressed", String(button.dataset.pointId === selectedEndpoint?.id));
    button.setAttribute("aria-disabled", String(saving));
    button.dataset.dragging = String(button.dataset.pointId === draggedEndpoint?.id);
    button.dataset.ready = String(Boolean(active && active.kind !== button.dataset.kind && !saving));
    button.draggable = !saving;
    if (!draggedEndpoint) delete button.dataset.over;
  }
}

function selectEndpoint(endpoint) {
  if (saving) return;
  if (selectedEndpoint?.id === endpoint.id) {
    clearSelection();
    return;
  }
  if (selectedEndpoint && selectedEndpoint.kind !== endpoint.kind) {
    connectEndpoints(selectedEndpoint, endpoint);
    return;
  }
  selectedEndpoint = endpoint;
  updatePlanningControls();
  const next = endpoint.kind === "button" ? "eine Funktion" : "eine Taste";
  planningMessage(`${endpoint.fullName} ausgewählt. Wähle jetzt ${next}.`);
}

function clearSelection() {
  const previous = selectedEndpoint;
  if (!previous || saving) return;
  selectedEndpoint = null;
  updatePlanningControls();
  focusEndpoint(previous.id);
  planningMessage("Auswahl aufgehoben.");
}

function focusEndpoint(id) {
  for (const button of nodes.board.querySelectorAll(".point")) {
    if (button.dataset.pointId === id) button.focus({ preventScroll: true });
  }
}

function connectEndpoints(source, target) {
  const [key, actuator] = source.kind === "button" ? [source, target] : [target, source];
  createLink(key.id, actuator.id);
}

function switchKeys(point) {
  return [{ id: point.id, name: "Taste 1" }, ...(point.buttons ?? [])].map((key) => ({
    id: key.id,
    name: key.name,
    fullName: `${point.name}, ${key.name}`,
    kind: "button",
  }));
}

function pointCard(endpoint, count) {
  const item = document.createElement("li");
  const button = document.createElement("button");
  button.type = "button";
  button.className = "point";
  button.dataset.pointId = endpoint.id;
  button.dataset.kind = endpoint.kind;
  button.setAttribute("aria-label", endpoint.fullName);
  const name = textElement("span", endpoint.name);
  name.className = "point-name";
  const active = textElement("span", count ? `${count} ${count === 1 ? "Verbindung" : "Verbindungen"}` : "Unverbunden");
  active.className = "point-count";
  active.id = `point-description-${encodeURIComponent(endpoint.id)}`;
  button.setAttribute("aria-describedby", active.id);
  button.append(name, active);

  button.addEventListener("click", () => selectEndpoint(endpoint));
  button.addEventListener("dragstart", (event) => {
    if (saving || !event.dataTransfer) {
      event.preventDefault();
      return;
    }
    draggedEndpoint = endpoint;
    event.dataTransfer.setData("text/plain", endpoint.id);
    event.dataTransfer.effectAllowed = "link";
    updatePlanningControls();
  });
  button.addEventListener("dragend", () => {
    draggedEndpoint = null;
    updatePlanningControls();
  });
  button.addEventListener("dragover", (event) => {
    if (!draggedEndpoint || draggedEndpoint.kind === endpoint.kind || saving) return;
    event.preventDefault();
    if (event.dataTransfer) event.dataTransfer.dropEffect = "link";
    button.dataset.over = "true";
  });
  button.addEventListener("dragleave", (event) => {
    if (!(event.relatedTarget instanceof Node) || !button.contains(event.relatedTarget)) {
      delete button.dataset.over;
    }
  });
  button.addEventListener("drop", (event) => {
    if (!draggedEndpoint || draggedEndpoint.kind === endpoint.kind || saving) return;
    event.preventDefault();
    const source = draggedEndpoint;
    draggedEndpoint = null;
    updatePlanningControls();
    connectEndpoints(source, endpoint);
  });
  item.append(button);
  return item;
}

function switchCard(point, keys, linkCounts) {
  const shell = document.createElement("li");
  shell.className = "switch-unit";
  const header = document.createElement("div");
  header.className = "switch-unit-header";
  const name = textElement("h4", point.name);
  const add = textElement("button", "+ Taste");
  add.type = "button";
  add.className = "add-key";
  add.setAttribute("aria-label", `Taste zu ${point.name} hinzufügen`);
  add.addEventListener("click", () => createPlanningKey(point));
  header.append(name, add);
  const controls = document.createElement("ul");
  controls.className = "switch-keys";
  for (const key of keys) controls.append(pointCard(key, linkCounts.get(key.id) || 0));
  shell.append(header, controls);
  return shell;
}

function renderPlanning() {
  const focusedId = document.activeElement?.dataset?.pointId;
  const endpoints = new Map();
  const keysBySwitch = new Map();
  for (const point of points) {
    if (point.kind === "switch") {
      const keys = switchKeys(point);
      keysBySwitch.set(point.id, keys);
      for (const key of keys) endpoints.set(key.id, key);
    } else {
      endpoints.set(point.id, { ...point, fullName: point.name });
    }
  }
  const groupAddresses = new Map(groups.map((group) => [group.id, group.address]));
  const linkCounts = new Map();
  const connections = document.createDocumentFragment();
  for (const link of links) {
    for (const id of [link.switch_id, link.actuator_id]) {
      linkCounts.set(id, (linkCounts.get(id) || 0) + 1);
    }
    const item = document.createElement("li");
    const source = textElement("span", endpoints.get(link.switch_id)?.fullName ?? "Taste");
    source.className = "link-from";
    const arrow = textElement("span", "→");
    arrow.className = "link-arrow";
    arrow.setAttribute("aria-label", "steuert");
    const target = textElement("span", endpoints.get(link.actuator_id)?.name ?? "Funktion");
    target.className = "link-to";
    const address = textElement("code", groupAddresses.get(link.group_address_id) ?? "Adresse offen");
    address.className = "link-address";
    address.hidden = !expert;
    item.append(source, arrow, target, address);
    connections.append(item);
  }
  nodes.links.replaceChildren(connections);
  nodes.linksEmpty.hidden = links.length > 0;

  const switches = document.createDocumentFragment();
  const actuators = document.createDocumentFragment();
  for (const point of points) {
    if (point.kind === "switch") {
      switches.append(switchCard(point, keysBySwitch.get(point.id), linkCounts));
    } else {
      actuators.append(pointCard(endpoints.get(point.id), linkCounts.get(point.id) || 0));
    }
  }
  nodes.switchesEmpty.hidden = switches.childElementCount > 0;
  nodes.actuatorsEmpty.hidden = actuators.childElementCount > 0;
  nodes.switchesEmpty.textContent = "Noch keine Schalter angelegt.";
  nodes.actuatorsEmpty.textContent = "Noch keine Funktionen oder Aktoren angelegt.";
  nodes.switches.replaceChildren(switches);
  nodes.actuators.replaceChildren(actuators);
  selectedEndpoint = endpoints.get(selectedEndpoint?.id) ?? null;
  draggedEndpoint = endpoints.get(draggedEndpoint?.id) ?? null;
  updatePlanningControls();
  if (focusedId) focusEndpoint(focusedId);
}

function applyProject(project) {
  nodes.project.textContent = project.name;
  nodes.schema.textContent = `Schema ${project.schema_version}`;
  groups = project.group_addresses;
  points = project.planning_points ?? [];
  links = project.planning_links ?? [];
  homeInventory = project.home_inventory ?? null;
  projectReady = true;
  renderGroups();
  renderInventory();
  renderPlanning();
}

function renderInventory() {
  const inventory = homeInventory;
  nodes.home.hidden = !inventory;
  if (!inventory) return;
  const rooms = new Map((inventory.rooms ?? []).map((room) => [room.id, room.name]));
  const bindings = inventory.home_assistant_bindings ?? [];
  const observed = inventory.observed_devices ?? [];
  const registered = inventory.registered_devices ?? [];
  const roomCounts = new Map();
  for (const binding of bindings) {
    if (rooms.has(binding.room_id)) {
      roomCounts.set(binding.room_id, (roomCounts.get(binding.room_id) ?? 0) + 1);
    }
  }
  const statusParts = [`${bindings.length} Zuordnungen`, `${rooms.size} Bereiche`];
  if (registered.length) statusParts.push(`${registered.length} hinterlegte Geräte`);
  nodes.homeCounts.textContent = statusParts.join(" · ");
  nodes.inventoryRoomsTitle.textContent = `Home-Assistant-Bereiche (${rooms.size})`;
  nodes.inventoryBindingsTitle.textContent = `Home-Assistant-Zuordnungen (${bindings.length})`;
  nodes.inventoryRooms.replaceChildren(...Array.from(rooms, ([id, name]) => {
    const row = textElement("li", name);
    const count = roomCounts.get(id) ?? 0;
    if (count) row.append(textElement("small", `${count} zugeordnete Einträge`));
    return row;
  }));
  const query = nodes.inventorySearch.value.trim().toLocaleLowerCase("de-AT");
  const addresses = new Map(groups.map((group) => [group.id, group.address]));
  const matches = bindings.filter((binding) => [
    binding.name, binding.registry_name, binding.entity_id, rooms.get(binding.room_id), binding.platform,
  ].some((value) => value?.toLocaleLowerCase("de-AT").includes(query)));
  nodes.inventoryEmpty.hidden = matches.length !== 0;
  nodes.inventoryBindings.replaceChildren(...matches.map((binding) => {
    const row = textElement("li", binding.name ?? binding.registry_name ?? binding.entity_id ?? "KNX-Ereignis");
    const subtitle = rooms.get(binding.room_id) ?? (binding.entity_id ? "Ohne zugeordneten Bereich" : null);
    if (subtitle) row.append(textElement("small", subtitle));
    if (expert) {
      const detail = Array.from(new Set((binding.targets ?? []).map((target) =>
        addresses.get(target.group_address_id)).filter(Boolean))).join(", ");
      if (detail) row.append(textElement("small", detail));
    }
    return row;
  }));
  nodes.inventoryDevicesPanel.hidden = !expert || (!observed.length && !registered.length);
  nodes.inventoryDevicesTitle.textContent =
    `KNX-Teilnehmer (${registered.length} hinterlegt, ${observed.length} beobachtet)`;
  nodes.inventoryDevices.replaceChildren(
    ...registered.map((device) => {
      const row = textElement("li", [device.individual_address, device.name].filter(Boolean).join(" · "));
      row.append(textElement("small", "In Home Assistant hinterlegt"));
      return row;
    }),
    ...observed.map((device) => {
      const row = textElement("li", device.individual_address);
      row.append(textElement("small", `${device.telegram_count} Telegramme beobachtet`));
      return row;
    }),
  );
}

async function readProjectResponse(response, fallback) {
  const data = await response.json().catch(() => null);
  if (!response.ok || !data || !Array.isArray(data.group_addresses)) {
    throw new Error(data?.error || fallback);
  }
  return data;
}

async function savePlanningChange(path, fields) {
  const response = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(fields),
  });
  return readProjectResponse(response, "Die Änderung konnte nicht gespeichert werden.");
}

async function createPoint(kind) {
  if (!projectReady || saving) return;
  const input = pointForms[kind].elements.name;
  const name = input.value.trim();
  if (!name) {
    planningMessage(kind === "switch" ? "Gib dem Schalter einen Namen." : "Gib der Funktion einen Namen.", "error");
    input.focus();
    return;
  }
  saving = true;
  updatePlanningControls();
  planningMessage("Wird gespeichert …");
  try {
    applyProject(await savePlanningChange("./api/points", { name, kind }));
    if (input.value.trim() === name) input.value = "";
    input.focus();
    planningMessage(`${name} hinzugefügt.`);
  } catch (error) {
    planningMessage("Der Name konnte nicht gespeichert werden.", "error", error.message);
  } finally {
    saving = false;
    updatePlanningControls();
  }
}

async function createPlanningKey(point) {
  if (!projectReady || saving) return;
  saving = true;
  updatePlanningControls();
  planningMessage("Taste wird hinzugefügt …");
  try {
    applyProject(await savePlanningChange("./api/buttons", { switch_id: point.id }));
    const key = points.find((item) => item.id === point.id)?.buttons?.at(-1);
    if (key) focusEndpoint(key.id);
    planningMessage(`${key?.name ?? "Taste"} zu ${point.name} hinzugefügt.`);
  } catch (error) {
    planningMessage("Die Taste konnte nicht hinzugefügt werden.", "error", error.message);
  } finally {
    saving = false;
    updatePlanningControls();
  }
}

async function createLink(keyId, actuatorId) {
  if (!projectReady || saving) return;
  if (links.some((link) => link.switch_id === keyId && link.actuator_id === actuatorId)) {
    planningMessage("Diese Taste und Funktion sind bereits verbunden.");
    return;
  }
  saving = true;
  updatePlanningControls();
  planningMessage("Verbindung wird gespeichert …");
  try {
    const project = await savePlanningChange("./api/links", { switch_id: keyId, actuator_id: actuatorId });
    selectedEndpoint = null;
    applyProject(project);
    const link = links.find((item) => item.switch_id === keyId && item.actuator_id === actuatorId);
    const address = groups.find((group) => group.id === link?.group_address_id)?.address;
    const confirm = "Verbindung im Projekt gespeichert.";
    planningMessage(confirm, "info", address ? `${confirm} Gruppenadresse ${address}.` : confirm);
  } catch (error) {
    planningMessage("Die Verbindung konnte nicht gespeichert werden.", "error", error.message);
  } finally {
    saving = false;
    updatePlanningControls();
  }
}

function renderGroups() {
  const query = nodes.groupSearch.value.trim().toLowerCase();
  const list = document.createDocumentFragment();
  for (const group of groups) {
    if (![group.name, group.address, group.dpt].some((value) => value?.toLowerCase().includes(query))) {
      continue;
    }
    const item = document.createElement("li");
    const info = textElement("span", group.name);
    if (group.dpt) info.append(textElement("small", `DPT ${group.dpt}`));
    item.append(textElement("code", group.address), info);
    list.append(item);
  }
  const empty = !list.childElementCount;
  nodes.groupsEmpty.textContent = groups.length ? "Keine passende Gruppenadresse." : "Das Projekt enthält noch keine Gruppenadressen.";
  nodes.groupsEmpty.hidden = !empty;
  nodes.groups.replaceChildren(list);
}

function matches(event) {
  const query = nodes.telegramSearch.value.trim().toLowerCase();
  const frame = event.telegram;
  return !query || [frame.source, frame.destination, frame.service, frame.message_type,
    frame.dpt, frame.raw_hex, event.group_name].some((value) => value?.toLowerCase().includes(query));
}

function row(event) {
  const frame = event.telegram;
  const line = document.createElement("tr");
  const stamp = textElement("td", time.format(event.timestamp_unix_ms));
  const source = textElement("td", frame.source ?? "—");
  const dest = textElement("td", frame.destination ?? "—");
  if (event.group_name) dest.append(textElement("small", event.group_name));
  const service = textElement("td", frame.service ?? frame.message_type ?? "Unbekannt");
  const value = document.createElement("td");
  if (frame.value !== null && frame.value !== undefined) {
    const display = typeof frame.value === "string" ? frame.value : JSON.stringify(frame.value);
    value.append(textElement("div", [display, frame.unit].filter(Boolean).join(" ")));
  }
  const raw = textElement("code", frame.raw_hex || "—");
  value.append(raw);
  if (frame.detail) value.append(textElement("small", frame.detail));
  line.append(stamp, source, dest, service, value);
  return line;
}

function updateCounts() {
  nodes.telegramCount.textContent = `${telegrams.length} im Verlauf`;
  const visible = nodes.runs.childElementCount > 0;
  nodes.telegramTable.hidden = !visible;
  nodes.monitorEmpty.hidden = visible;
  nodes.monitorEmpty.textContent = telegrams.length ? "Keine passenden Telegramme." : "Noch keine Telegramme im Verlauf.";
}

function renderTelegrams() {
  nodes.runs.replaceChildren(...telegrams.filter(matches).map(row));
  updateCounts();
}

function flushReceived() {
  const latest = received;
  received = [];
  renderQueued = false;
  for (const event of latest) {
    if (telegrams.length === limit) {
      const dropped = telegrams.pop();
      if (matches(dropped)) nodes.runs.lastElementChild?.remove();
    }
    telegrams.unshift(event);
    if (matches(event)) nodes.runs.prepend(row(event));
  }
  updateCounts();
}

function monitorMessage(event) {
  switch (event.type) {
    case "offline":
      status(event.type, "Projektansicht · offline");
      break;
    case "connecting":
      status(event.type, "Busverbindung wird geöffnet", "KNX-Tunnel wird geöffnet");
      break;
    case "connected":
      status(event.type, "Busverbindung aktiv", `Live · Tunnel ${event.individual_address}`);
      break;
    case "disconnected":
      status(event.type, "Busverbindung getrennt", `KNX-Tunnel getrennt · ${event.error}`);
      break;
    case "telegram":
      if (received.length === limit) {
        received.shift();
        showGap(1);
      }
      received.push(event);
      if (!renderQueued) {
        renderQueued = true;
        requestAnimationFrame(flushReceived);
      }
      break;
    case "gap":
      showGap(event.count);
      break;
  }
}

function showGap(count) {
  missed += count;
  nodes.streamGap.textContent = `Monitorlücke · ${missed} Ereignisse übersprungen`;
  nodes.streamGap.hidden = false;
}

function connectMonitor() {
  const url = new URL("./api/events", location.href);
  url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
  const socket = new WebSocket(url);
  socket.addEventListener("open", () => {
    received = [];
    telegrams = [];
    renderTelegrams();
  });
  socket.addEventListener("message", ({ data }) => monitorMessage(JSON.parse(data)));
  socket.addEventListener("close", () => {
    status("disconnected", "Verbindung zum Dienst getrennt", "Lokaler Monitor getrennt · erneuter Verbindungsaufbau");
    setTimeout(connectMonitor, 1500);
  });
}

nodes.groupSearch.addEventListener("input", renderGroups);
nodes.telegramSearch.addEventListener("input", renderTelegrams);
for (const [kind, form] of Object.entries(pointForms)) {
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    createPoint(kind);
  });
}
nodes.cancelSelection.addEventListener("click", clearSelection);
nodes.expert.addEventListener("click", toggleExpert);
nodes.inventorySearch.addEventListener("input", renderInventory);
nodes.planner.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && selectedEndpoint && !saving) {
    event.preventDefault();
    clearSelection();
  }
});
fetch("./api/project")
  .then((response) => readProjectResponse(response, "Projekt konnte nicht geladen werden."))
  .then(applyProject)
  .catch((error) => {
    nodes.project.textContent = "Projekt nicht verfügbar";
    nodes.switchesEmpty.hidden = true;
    nodes.actuatorsEmpty.hidden = true;
    planningMessage("Projekt konnte nicht geladen werden.", "error", error.message);
  });
connectMonitor();
