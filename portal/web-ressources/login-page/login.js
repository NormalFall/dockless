// Same-origin: the device serving the page also serves the API.
const API_BASE = ""; // "" = current origin

// Token storage is shared with the config page (see config-page/app.js).
const TOKEN_KEY = "configuration-portal.token";

const form = document.getElementById("login-form");
const passwordInput = document.getElementById("password");
const statusEl = document.getElementById("status");
const submitBtn = form.querySelector("button[type=submit]");

function readToken() {
  try {
    return localStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}

function storeToken(token) {
  try {
    localStorage.setItem(TOKEN_KEY, token);
  } catch {
    // Ignore storage failures; the config page will simply ask to log in again.
  }
}

function clearToken() {
  try {
    localStorage.removeItem(TOKEN_KEY);
  } catch {
    // Ignore.
  }
}

function setStatus(message, kind = "") {
  statusEl.textContent = message;
  statusEl.className = kind;
}

function showForm() {
  form.hidden = false;
  passwordInput.focus();
}

async function validateToken(token) {
  const headers = token ? { Authorization: `Bearer ${token}` } : {};
  try {
    const res = await fetch(`${API_BASE}/api/validate_token`, { headers });
    return res.ok;
  } catch {
    return false;
  }
}

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  setStatus("");

  if (!passwordInput.value) {
    setStatus("Please enter the password.", "err");
    return;
  }

  submitBtn.disabled = true;
  try {
    const res = await fetch(`${API_BASE}/api/login`, {
      method: "POST",
      headers: { "Content-Type": "text/plain;charset=UTF-8" },
      body: passwordInput.value,
    });

    if (res.status === 401 || res.status === 403) {
      throw new Error("Incorrect password.");
    }
    if (!res.ok) {
      throw new Error(`Login failed (HTTP ${res.status}).`);
    }

    const token = (await res.text()).trim();
    if (!token) throw new Error("The server returned an empty token.");

    storeToken(token);
    window.location.replace("/");
  } catch (err) {
    setStatus(err.message, "err");
  } finally {
    submitBtn.disabled = false;
  }
});

// If there is already a valid token, skip the login form entirely.
(async () => {
  const token = readToken();
  if (await validateToken(token)) {
    window.location.replace("/");
    return;
  }
  if (token) clearToken();
  showForm();
})();
