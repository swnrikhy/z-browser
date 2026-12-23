// Z Browser shell UI. All state lives in Rust (browser.json);
// this file renders the sidebar and forwards actions. Only the
// active tab has a live page webview — every other tab sleeps.

const invoke = window.__TAURI__.core.invoke;
const listen = window.__TAURI__.event.listen;

const $ = (id) => document.getElementById(id);
const sidebarEl = $("sidebar");
const addressEl = $("address");
const favoritesEl = $("favorites");
const tabsEl = $("tabs");
const workspacesEl = $("workspaces");
const homeEl = $("home");
const toastEl = $("toast");

let state = null;
let sidebarOpen = true;
let toastTimer = null;

const BADGE_COLORS = [
  "#e5484d", "#30a46c", "#3e63dd", "#8e4ec6",
  "#e93d82", "#f76b15", "#12a594", "#6e56cf",
];

function badgeColor(text) {
  let hash = 0;
  for (const ch of text || "?") hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
  return BADGE_COLORS[hash % BADGE_COLORS.length];
}

function badge(text, title, url) {
  const el = document.createElement("span");
  el.className = "badge";
  el.style.background = badgeColor(title || text);
  el.textContent = (text || "?").trim().charAt(0).toUpperCase() || "?";
  // Real site favicon over the letter badge; letter stays as the
  // fallback when the site has none.
  try {
    const origin = new URL(url).origin;
    if (origin.startsWith("http")) {
      const img = document.createElement("img");
      img.alt = "";
      img.src = `${origin}/favicon.ico`;
      img.addEventListener("error", () => img.remove());
      el.appendChild(img);
    }
  } catch { /* no URL yet: letter badge only */ }
  return el;
}

function hostOf(url) {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url || "";
  }
}

function activeWorkspace() {
  return state?.workspaces.find((w) => w.id === state.activeWorkspace) || null;
}

function activeTab() {
  const workspace = activeWorkspace();
  if (!workspace) return null;
  return workspace.tabs.find((t) => t.id === workspace.activeTab) || null;
}

function showToast(message) {
  toastEl.textContent = message;
  toastEl.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { toastEl.hidden = true; }, 4200);
}

async function call(command, args) {
  try {
    const result = await invoke(command, args || {});
    if (result && result.workspaces) render(result);
    return result;
  } catch (error) {
    showToast(String(error));
    return null;
  }
}

function reportLayout() {
  invoke("set_layout", {
    sidebarOpen,
    viewportW: window.innerWidth,
    viewportH: window.innerHeight,
  }).catch(() => {});
}

function render(next) {
  state = next;
  sidebarOpen = state.sidebarOpen;
  sidebarEl.hidden = !sidebarOpen;
  $("show-sidebar").hidden = sidebarOpen;

  const workspace = activeWorkspace();
  const tab = activeTab();
  const onHome = !tab || !tab.url;

  // Address field shows just the host (like the preview's
  // "youtube.com"); focusing it reveals the full URL for editing.
  if (document.activeElement !== addressEl) {
    addressEl.value = tab && tab.url ? hostOf(tab.url) : "";
    addressEl.placeholder = "Cari atau ketik alamat…";
  }
  const pinned = tab && tab.url && state.favorites.some((f) => f.url === tab.url);
  $("pin").classList.toggle("pinned", Boolean(pinned));

  // Favorites grid (pinned).
  favoritesEl.replaceChildren();
  if (!state.favorites.length) {
    const empty = document.createElement("p");
    empty.className = "favorites-empty";
    empty.textContent = "Belum ada favorit. Pin halaman pakai ☆ di kolom alamat.";
    favoritesEl.appendChild(empty);
  }
  for (const favorite of state.favorites) {
    const button = document.createElement("button");
    button.className = "favorite";
    button.title = `${favorite.title} — ${favorite.url}`;
    button.appendChild(badge(favorite.title, favorite.url, favorite.url));
    const remove = document.createElement("span");
    remove.className = "remove";
    remove.textContent = "×";
    remove.title = "Lepas pin";
    remove.addEventListener("click", (event) => {
      event.stopPropagation();
      call("remove_favorite", { url: favorite.url });
    });
    button.appendChild(remove);
    button.addEventListener("click", () =>
      call("open_url_tab", { url: favorite.url, title: favorite.title }));
    favoritesEl.appendChild(button);
  }

  // Today's tabs for the active workspace. Non-active tabs sleep.
  tabsEl.replaceChildren();
  for (const item of workspace ? workspace.tabs : []) {
    const row = document.createElement("button");
    row.className = "tab" + (tab && item.id === tab.id ? " active" : "");
    row.title = item.url || "Tab baru";
    row.appendChild(badge(item.title || hostOf(item.url), item.url || item.title, item.url));
    const title = document.createElement("span");
    title.className = "tab-title";
    title.textContent = item.title || hostOf(item.url) || "Tab baru";
    row.appendChild(title);
    const close = document.createElement("span");
    close.className = "close";
    close.textContent = "×";
    close.title = "Tutup tab";
    close.addEventListener("click", (event) => {
      event.stopPropagation();
      call("close_tab", { id: item.id });
    });
    row.appendChild(close);
    row.addEventListener("click", () => call("switch_tab", { id: item.id }));
    tabsEl.appendChild(row);
  }

  // Workspaces at the bottom.
  workspacesEl.replaceChildren();
  for (const item of state.workspaces) {
    const button = document.createElement("button");
    button.className = "workspace" + (item.id === state.activeWorkspace ? " active" : "");
    button.appendChild(badge(item.name, item.id));
    const name = document.createElement("span");
    name.textContent = item.name;
    button.appendChild(name);
    button.addEventListener("click", () => call("switch_workspace", { id: item.id }));
    workspacesEl.appendChild(button);
  }

  // Home page (empty tab): favorites + local history, no webview.
  homeEl.hidden = !onHome;
  if (onHome) {
    const homeFavorites = $("home-favorites");
    homeFavorites.replaceChildren();
    for (const favorite of state.favorites) {
      const button = document.createElement("button");
      button.className = "home-favorite";
      button.appendChild(badge(favorite.title, favorite.url, favorite.url));
      const name = document.createElement("span");
      name.textContent = favorite.title;
      button.appendChild(name);
      button.addEventListener("click", () =>
        call("open_url_tab", { url: favorite.url, title: favorite.title }));
      homeFavorites.appendChild(button);
    }
    const historyEl = $("home-history");
    historyEl.replaceChildren();
    if (!state.history.length) {
      const empty = document.createElement("p");
      empty.className = "home-note";
      empty.textContent = "Belum ada riwayat. Ketik alamat di sidebar buat mulai.";
      historyEl.appendChild(empty);
    }
    for (const entry of state.history) {
      const row = document.createElement("button");
      row.className = "history-item";
      const title = document.createElement("span");
      title.className = "h-title";
      title.textContent = entry.title;
      const url = document.createElement("span");
      url.className = "h-url";
      url.textContent = hostOf(entry.url);
      row.append(title, url);
      row.addEventListener("click", () =>
        call("open_url_tab", { url: entry.url, title: entry.title }));
      historyEl.appendChild(row);
    }
  }

  reportLayout();
}

// ------------------------------------------------------------ wiring

$("address-form").addEventListener("submit", (event) => {
  event.preventDefault();
  const input = addressEl.value.trim();
  if (!input) return;
  addressEl.blur();
  call("navigate", { input });
});

addressEl.addEventListener("focus", () => {
  const tab = activeTab();
  if (tab && tab.url) addressEl.value = tab.url;
  addressEl.select();
});
addressEl.addEventListener("blur", () => { if (state) render(state); });

$("pin").addEventListener("click", () => call("toggle_favorite"));
$("new-tab").addEventListener("click", () => call("new_tab"));
$("back").addEventListener("click", () => call("go_back"));
$("forward").addEventListener("click", () => call("go_forward"));
$("reload").addEventListener("click", () => call("reload_page"));
$("clear-history").addEventListener("click", () => call("clear_history"));

$("hide-sidebar").addEventListener("click", () => {
  sidebarOpen = false;
  sidebarEl.hidden = true;
  $("show-sidebar").hidden = false;
  reportLayout();
});

$("show-sidebar").addEventListener("click", () => {
  sidebarOpen = true;
  sidebarEl.hidden = false;
  $("show-sidebar").hidden = true;
  reportLayout();
});

document.addEventListener("keydown", (event) => {
  if (!event.metaKey || event.altKey || event.ctrlKey) return;
  const key = (event.key || "").toLowerCase();
  if (key === "t") { event.preventDefault(); call("new_tab"); }
  else if (key === "w") {
    event.preventDefault();
    const tab = activeTab();
    if (tab) call("close_tab", { id: tab.id });
  } else if (key === "l") {
    event.preventDefault();
    if (!sidebarOpen) $("show-sidebar").click();
    addressEl.focus();
  } else if (key === "r") { event.preventDefault(); call("reload_page"); }
});

window.addEventListener("resize", reportLayout);

listen("state-changed", (event) => render(event.payload));
listen("shell-toast", (event) => showToast(event.payload));
listen("focus-address", () => {
  if (!sidebarOpen) $("show-sidebar").click();
  addressEl.focus();
});
listen("refit-bounds", () => reportLayout());

call("get_state").then(() => reportLayout());
