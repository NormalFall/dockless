// ---- Runtime configuration -----------------------------------------
// Same-origin: the device serving the page also serves the API and the layout.
// Point `base` elsewhere (e.g. a remote dashboard) if the page is static.
const API_BASE = ""; // "" = current origin

// ---- Authentication ------------------------------------------------
// The token is issued by POST /api/login and kept in localStorage. API calls
// send it as a bearer token; the pages themselves are static, so access
// control happens here before any configuration data is requested.
const TOKEN_KEY = "configuration-portal.token";

function readToken() {
  try {
    return localStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}

function clearToken() {
  try {
    localStorage.removeItem(TOKEN_KEY);
  } catch {
    // Ignore storage failures.
  }
}

function redirectToLogin() {
  window.location.replace("/login.html");
}

function authHeaders(extra = {}) {
  const token = readToken();
  return token ? { ...extra, Authorization: `Bearer ${token}` } : extra;
}

async function hasValidToken() {
  try {
    // Requests without a token are still sent: auth backends such as NoAuth
    // intentionally accept them.
    const res = await fetch(`${API_BASE}/api/validate_token`, {
      headers: authHeaders(),
    });
    return res.ok;
  } catch {
    return false;
  }
}

function authFailed(res) {
  return res.status === 401 || res.status === 403;
}

async function json(path) {
  const res = await fetch(`${API_BASE}${path}`, { headers: authHeaders() });
  if (!res.ok) {
    if (authFailed(res)) {
      clearToken();
      redirectToLogin();
    }
    throw new Error(`${path} -> HTTP ${res.status}`);
  }
  return res.json();
}

// ---- Layout description --------------------------------------------
// Every node has the same shape:
//   {
//     id:           string   -> JSON key (unused by "subsection")
//     label:        string   -> display title
//     type:         "string" | "number" | "enum" | "subsection"
//     path:         string   -> page URL for top-level sections only
//     data:         any      -> type-specific payload (see below)
//     restrictions: object   -> type-specific validation/display hints
//     required:     boolean
//   }
//
// data by type:
//   string      -> null
//   number      -> null
//   enum        -> { [key]: { label, fields: Node[] } }
//   subsection  -> Node[]   (visual grouping only; its
//                            children serialize at the parent's level)
//
// The layout is generated on the server from the `ConfigsRoot` derive and
// served at `/layout`. Each top-level node is a config section. Each section
// has its own HTML page; this script only loads and saves the section named by
// the page's `data-config-section` attribute.

// ---- Layout helpers ------------------------------------------------
// Subsections are visual only, so data-bearing fields are flattened
// out of them wherever they appear.
function flatten(fields) {
  return fields.flatMap((node) => {
    const n = norm(node);
    return n.type === "subsection" ? flatten(n.data) : [n];
  });
}

// ---- State model ---------------------------------------------------
// String state:  "" | string
// Number state:  null | number
// Enum state:    { variant: "<active key>", data: { "<key>": <struct state> } }
// Struct state:  { "<field id>": <state>, ... }   (flat, subsections included)

function makeState(node) {
  switch (node.type) {
    case "string": return "";
    case "number": return null;
    case "enum":   return { variant: Object.keys(node.data)[0], data: {} };
  }
}

function makeStruct(fields) {
  return Object.fromEntries(flatten(fields).map((f) => [f.id, makeState(f)]));
}

function activeStruct(enumNode, enumState) {
  const key = enumState.variant;
  return (enumState.data[key] ??= makeStruct(enumNode.data[key].fields));
}

// ---- Rendering -----------------------------------------------------
let rootState = {};

function labelled(text, required, control) {
  const label = document.createElement("label");
  label.append(document.createTextNode(text + (required ? " *" : "")), control);
  return label;
}

// Lazily ensure every node carries the properties the renderers rely on.
function norm(node) {
  return {
    id: node.id,
    label: node.label ?? node.id,
    type: node.type,
    data: node.data ?? null,
    restrictions: node.restrictions ?? {},
    required: !!node.required,
  };
}

function renderStruct(fields, state, container) {
  for (const raw of fields) {
    const node = norm(raw);
    if (node.type === "subsection") {
      const fieldset = document.createElement("fieldset");
      fieldset.id = `section-${node.id}`;
      const legend = document.createElement("legend");
      legend.textContent = node.label;
      fieldset.append(legend);
      renderStruct(node.data, state, fieldset);
      container.append(fieldset);
    } else {
      container.append(renderField(node, state));
    }
  }
}

function renderField(node, parentState) {
  return node.type === "enum" ? renderEnum(node, parentState) : renderLeaf(node, parentState);
}

function renderLeaf(node, parentState) {
  const input = document.createElement("input");
  input.name = node.id;

  if (node.type === "number") {
    input.type = "number";
    if (node.restrictions.min !== undefined) input.min = node.restrictions.min;
    if (node.restrictions.max !== undefined) input.max = node.restrictions.max;
    input.value = parentState[node.id] ?? "";
    input.addEventListener("input", () => {
      parentState[node.id] = input.value === "" ? null : Number(input.value);
    });
  } else {
    const isPassword = !!node.restrictions.password;
    input.type = isPassword ? "password" : "text";
    input.autocomplete = isPassword ? "new-password" : "off";
    if (node.restrictions.max_length) input.maxLength = node.restrictions.max_length;
    input.value = parentState[node.id];
    input.addEventListener("input", () => {
      parentState[node.id] = input.value;
    });
  }

  return labelled(node.label, node.required, input);
}

function renderEnum(node, parentState) {
  const enumState = parentState[node.id];

  const select = document.createElement("select");
  select.name = node.id;
  for (const [key, variant] of Object.entries(node.data)) {
    const option = document.createElement("option");
    option.value = key;
    option.textContent = variant.label ?? key;
    select.append(option);
  }
  select.value = enumState.variant;

  const body = document.createElement("div");
  body.className = "variant-body";

  const drawVariant = () => {
    body.replaceChildren();
    const variant = node.data[enumState.variant];
    renderStruct(variant.fields, activeStruct(node, enumState), body);
  };

  select.addEventListener("change", () => {
    enumState.variant = select.value;
    drawVariant();
  });

  drawVariant();

  const wrap = document.createElement("div");
  wrap.className = "enum-field";
  wrap.append(labelled(node.label, node.required, select), body);
  return wrap;
}

// ---- Serialization (serde-style externally tagged enums) -----------
function serializeStruct(fields, state) {
  const out = {};
  for (const node of flatten(fields)) {
    out[node.id] = serializeField(node, state[node.id]);
  }
  return out;
}

function serializeField(node, value) {
  if (node.type === "enum") {
    const variant = node.data[value.variant];
    // Unit variants serialize as a bare string, like serde does.
    if (flatten(variant.fields).length === 0) return value.variant;
    return { [value.variant]: serializeStruct(variant.fields, activeStruct(node, value)) };
  }
  if (node.type === "number") return value;
  return value === "" ? null : value;
}

// ---- Validation ----------------------------------------------------
function validateStruct(fields, state, errors = []) {
  for (const node of flatten(fields)) validateField(node, state[node.id], errors);
  return errors;
}

function validateField(node, value, errors) {
  const r = node.restrictions;

  if (node.type === "enum") {
    const variant = node.data[value.variant];
    validateStruct(variant.fields, activeStruct(node, value), errors);
    return;
  }

  if (node.type === "number") {
    if (value === null) {
      if (node.required) errors.push(`${node.label} is required.`);
      return;
    }
    if (r.min !== undefined && value < r.min)
      errors.push(`${node.label} must be at least ${r.min}.`);
    if (r.max !== undefined && value > r.max)
      errors.push(`${node.label} must be at most ${r.max}.`);
    return;
  }

  // string
  if (!value) {
    if (node.required) errors.push(`${node.label} is required.`);
    return;
  }
  if (r.min_length && value.length < r.min_length)
    errors.push(`${node.label} must be at least ${r.min_length} characters.`);
  if (r.max_length && value.length > r.max_length)
    errors.push(`${node.label} must be at most ${r.max_length} characters.`);
}

// ---- Loading server state into the local form state ----------------
function setFieldValue(node, value) {
  if (node.type === "enum") {
    // Server: bare string for unit variants, { "key": {...} } otherwise.
    const keys = Object.keys(node.data);
    let variant;
    let payload = value;
    if (typeof value === "string") {
      variant = value;
      payload = {};
    } else {
      variant = keys.find((k) => value && k in value) ?? keys[0];
      payload = value?.[variant] ?? {};
    }
    rootState[node.id] = { variant, data: { [variant]: payload } };
  } else {
    rootState[node.id] = value;
  }
}

async function loadSection(layoutSection) {
  const data = await json(`/api/config/${layoutSection.id}`).catch(() => ({}));
  for (const field of flatten(layoutSection.data)) {
    if (Object.prototype.hasOwnProperty.call(data, field.id)) {
      setFieldValue(field, data[field.id]);
    }
  }
}

// ---- Form wiring ---------------------------------------------------
const form = document.getElementById("config-form");
const fieldsEl = document.getElementById("fields");
const status = document.getElementById("status");
const submitBtn = form.querySelector("button[type=submit]");
const sectionId = document.body.dataset.configSection;
let activeSection = null;

function setStatus(message, kind = "") {
  status.textContent = message;
  status.className = kind;
}

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  setStatus("");

  if (!activeSection) return;

  const errors = validateStruct(activeSection.data, rootState);
  if (errors.length) {
    setStatus(errors.join("\n"), "err");
    return;
  }

  submitBtn.disabled = true;
  try {
    // Only this page's section is saved, to /api/update/<section>.
    const payload = serializeStruct(activeSection.data, rootState);
    const res = await fetch(`${API_BASE}/api/update/${activeSection.id}`, {
      method: "POST",
      headers: authHeaders({ "Content-Type": "application/json" }),
      body: JSON.stringify(payload),
    });
    if (!res.ok) {
      if (authFailed(res)) {
        clearToken();
        redirectToLogin();
      }
      throw new Error(`Server responded ${res.status} for ${activeSection.id}`);
    }
    // Refresh the form state for this section from the server.
    await loadSection(activeSection);
    setStatus("Configuration saved.", "ok");
  } catch (err) {
    setStatus(`Failed: ${err.message}`, "err");
  } finally {
    submitBtn.disabled = false;
  }
});

// ---- Init ----------------------------------------------------------
let LAYOUT = [];

function renderNav() {
  const nav = document.getElementById("section-nav");
  if (!nav) return;
  nav.replaceChildren();
  for (const section of LAYOUT) {
    const link = document.createElement("a");
    link.href = section.path ?? `/${section.id}.html`;
    link.textContent = section.label ?? section.id;
    if (section.id === sectionId) link.classList.add("active");
    nav.append(link);
  }
}

async function init() {
  if (!(await hasValidToken())) {
    clearToken();
    redirectToLogin();
    return;
  }

  LAYOUT = await json("/layout");
  activeSection = LAYOUT.find((section) => section.id === sectionId);
  if (!activeSection) throw new Error(`Unknown config section: ${sectionId}`);

  const title = activeSection.label ?? activeSection.id;
  document.title = `${title} · Configuration`;
  document.querySelector(".content-head h1").textContent = title;

  rootState = makeStruct(activeSection.data);
  await loadSection(activeSection);
  renderNav();
  renderStruct(activeSection.data, rootState, fieldsEl);
}

init().catch((err) => setStatus(`Failed to load config page: ${err.message}`, "err"));