// The Hub viewer: a work bench over the read-only API of server/src/viewer.ts. Browse is three
// panes: a facet rail with counts (/api/facets), a list grouped by day, and a detail pane that shows
// each kind its own way. The list is the three kinds (/api/items), or the transcripts alone
// (/api/records) when a search or a transcript filter is set. Insights and NAS are their own views.
// Every text from the API goes into the page as a text node (textContent). A search match is a
// <mark> element built here from the [start, end) offsets of the snippet. No innerHTML anywhere,
// and no style attribute (the CSP allows none): a computed position goes through el.style.
// ?state=transcript|annotation|appshot|insights|nas opens the page on that state.
"use strict";

const $ = (id) => document.getElementById(id);

// ---- Icons and elements -------------------------------------------------------------------------

const ICON = {
  browse: "M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01",
  insights: "M3 3v18h18M7 15l4-4 3 3 5-6",
  nas: "M4 4h16v6H4zM4 14h16v6H4zM8 7h.01M8 17h.01",
  transcript: "M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3zM19 10v2a7 7 0 0 1-14 0v-2M12 19v3",
  annotation: "M15 10l5-3v10l-5-3zM3 6h12v12H3z",
  appshot: "M3 4h18v16H3zM3 9h18M6 6.5h.01M9 6.5h.01",
  search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM21 21l-4.35-4.35",
  audio: "M11 5L6 9H2v6h4l5 4zM15.5 8.5a5 5 0 0 1 0 7",
  moon: "M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z",
  sun: "M12 3v2M12 19v2M5 12H3M21 12h-2M6.3 6.3 4.9 4.9M19.1 19.1l-1.4-1.4M6.3 17.7l-1.4 1.4M19.1 4.9l-1.4 1.4M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z",
  left: "M15 18l-6-6 6-6",
  right: "M9 18l6-6-6-6",
  up: "M18 15l-6-6-6 6",
  down: "M6 9l6 6 6-6",
  pin: "M12 22s-7-6.5-7-12a7 7 0 0 1 14 0c0 5.5-7 12-7 12zM12 10h.01",
  click: "M4 4l7 17 2.5-7.5L21 11z",
  drawing: "M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z",
  file: "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8zM14 2v6h6",
};

function svg(name) {
  const ns = "http://www.w3.org/2000/svg";
  const s = document.createElementNS(ns, "svg");
  for (const [k, v] of Object.entries({
    viewBox: "0 0 24 24",
    "aria-hidden": "true",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "1.75",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
  }))
    s.setAttribute(k, v);
  const p = document.createElementNS(ns, "path");
  p.setAttribute("d", ICON[name]);
  s.append(p);
  return s;
}

/// An element. attrs: class, text (a text node), on<event> (a listener), or an attribute.
function h(tag, attrs, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === null || v === undefined || v === false) continue;
    if (k === "class") el.className = v;
    else if (k === "text") el.textContent = String(v);
    else if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else el.setAttribute(k, v === true ? "" : String(v));
  }
  for (const kid of kids.flat(Infinity))
    if (kid !== null && kid !== undefined && kid !== false)
      el.append(typeof kid === "string" ? document.createTextNode(kid) : kid);
  return el;
}

for (const el of document.querySelectorAll("[data-icon]")) el.append(svg(el.dataset.icon));

// ---- Formats ------------------------------------------------------------------------------------

const number = (n) => (typeof n === "number" ? n.toLocaleString() : "Unknown");
const validDate = (s) => {
  if (!s) return null;
  const d = new Date(s);
  return Number.isNaN(d.getTime()) ? null : d;
};
const when = (s) => {
  if (!s) return "Unknown time";
  const d = validDate(s);
  return d ? d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "medium" }) : String(s);
};
const clock = (s) => {
  const d = validDate(s);
  return d ? d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }) : "No time";
};
const dayKey = (d) => `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}`;
function dayLabel(s) {
  const d = validDate(s);
  if (!d) return "No time";
  const label = d.toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric", year: "numeric" });
  const today = new Date();
  const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
  if (dayKey(d) === dayKey(today)) return `Today · ${label}`;
  if (dayKey(d) === dayKey(yesterday)) return `Yesterday · ${label}`;
  return label;
}
const size = (n) => {
  if (typeof n !== "number") return "Unknown";
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return i === 0 ? `${number(n)} bytes` : `${v.toFixed(v >= 100 ? 0 : 1)} ${units[i]}`;
};
/// A length as m:ss.
const length = (s) => {
  if (typeof s !== "number" || !Number.isFinite(s)) return null;
  const m = Math.floor(s / 60);
  return `${m}:${String(Math.floor(s - m * 60)).padStart(2, "0")}`;
};
const ago = (s) => {
  const ms = Date.now() - new Date(s).getTime();
  if (!Number.isFinite(ms)) return "";
  const hours = ms / 3_600_000;
  if (hours < 1) return `${Math.max(0, Math.round(ms / 60_000))} min ago`;
  if (hours < 48) return `${hours.toFixed(1)} h ago`;
  return `${Math.round(hours / 24)} days ago`;
};
const wordCount = (t) => (typeof t === "string" && t.trim() ? t.trim().split(/\s+/).length : 0);

const SOURCE = { transcriber: "Transcriber", "wispr-flow": "Wispr Flow", parley: "Parley" };
const KIND = {
  transcript: { label: "Transcript", plural: "Transcripts" },
  annotation: { label: "Annotation", plural: "Annotations" },
  appshot: { label: "App shot", plural: "App shots" },
};
/// The filters that only transcripts have. Any of them set lists the transcripts alone.
const TRANSCRIPT_FILTERS = ["source", "mode", "audio"];

// ---- API ----------------------------------------------------------------------------------------

class ApiError extends Error {
  constructor(status, code, message) {
    super(message || code || `HTTP ${status}`);
    this.status = status;
    this.code = code;
  }
}

async function api(path, signal) {
  let r;
  try {
    r = await fetch(path, { signal, headers: { Accept: "application/json" } });
  } catch (e) {
    if (e.name === "AbortError") throw e;
    throw new ApiError(0, "network", "The viewer did not answer. Check the connection.");
  }
  if (!r.ok) {
    let body = {};
    try {
      body = await r.json();
    } catch {
      // A reply with no JSON body keeps the status only.
    }
    throw new ApiError(r.status, body.error, body.message || body.error || `HTTP ${r.status}`);
  }
  return r.json();
}

/// The error state of a view: the message and a Retry button.
function failure(message, retry) {
  return h(
    "div",
    { class: "failure", role: "alert" },
    h("p", { text: message }),
    retry ? h("button", { class: "btn", type: "button", onclick: retry, text: "Retry" }) : null,
  );
}

function empty(title, text) {
  return h("div", { class: "empty" }, h("h2", { text: title }), text ? h("p", { class: "note", text }) : null);
}

/// A text with <mark> elements at the [start, end) offsets. Offsets are UTF-16 indexes, as the
/// server makes them with String.matchAll. Bad or overlapping offsets are skipped.
function marked(text, marks) {
  const frag = document.createDocumentFragment();
  let at = 0;
  for (const pair of Array.isArray(marks) ? marks : []) {
    const [start, end] = pair;
    if (!Number.isInteger(start) || !Number.isInteger(end)) continue;
    if (start < at || end <= start || end > text.length) continue;
    if (start > at) frag.append(document.createTextNode(text.slice(at, start)));
    frag.append(h("mark", { text: text.slice(start, end) }));
    at = end;
  }
  if (at < text.length) frag.append(document.createTextNode(text.slice(at)));
  return frag;
}

/// Fade a newly mounted view in (opacity only; the CSS skips it under reduced motion).
function fadeIn(el) {
  el.classList.remove("fade");
  void el.offsetWidth;
  el.classList.add("fade");
}

// ---- Facets: counts and app names ---------------------------------------------------------------

const facets = { data: null, loading: null };

/// The name of an app: a known bundle id's name, else the stored value.
const appName = (app) => (app ? (facets.data?.app_names?.[app] ?? app) : null);

async function loadFacets() {
  facets.loading ??= api("/api/facets")
    .then((data) => {
      facets.data = data;
      const all = data.kinds?.all;
      if (typeof all === "number") {
        $("total").textContent = `${number(all)} records`;
        $("total").hidden = false;
      }
      drawRail();
      if (browse.shown.length && !browse.loading) drawRows();
    })
    .catch(() => {
      // The rail works without counts. A later load tries again.
      facets.loading = null;
    });
  return facets.loading;
}

// ---- Shell: sidebar, theme, views -----------------------------------------------------------------

const store = {
  get(key) {
    try {
      return localStorage.getItem(`hub-viewer.${key}`);
    } catch {
      return null;
    }
  },
  set(key, value) {
    try {
      localStorage.setItem(`hub-viewer.${key}`, value);
    } catch {
      // A browser that blocks storage keeps the choice for this page only.
    }
  },
};

function initShell() {
  const shell = document.querySelector(".ds-shell");
  const toggle = $("sidebar-toggle");
  const set = (state) => {
    shell.dataset.sidebar = state;
    toggle.setAttribute("aria-expanded", String(state === "expanded"));
    toggle.title = `${state === "expanded" ? "Collapse" : "Expand"} sidebar (⌘\\)`;
    for (const a of document.querySelectorAll(".ds-nav-item")) {
      if (state === "collapsed") a.title = a.textContent.trim();
      else a.removeAttribute("title");
    }
  };
  set(store.get("sidebar") || (matchMedia("(max-width: 800px)").matches ? "collapsed" : "expanded"));
  const flip = () => {
    const next = shell.dataset.sidebar === "expanded" ? "collapsed" : "expanded";
    set(next);
    store.set("sidebar", next);
  };
  toggle.addEventListener("click", flip);
  addEventListener("keydown", (e) => {
    if ((e.key === "\\" || e.code === "Backslash") && (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey) {
      e.preventDefault();
      flip();
    }
  });

  const theme = $("theme");
  const setTheme = (dark) => {
    document.documentElement.dataset.theme = dark ? "dark" : "light";
    theme.setAttribute("aria-pressed", String(dark));
    const label = dark ? "Light theme" : "Dark theme";
    theme.setAttribute("aria-label", label);
    theme.title = label;
    theme.replaceChildren(svg(dark ? "sun" : "moon"));
  };
  const stored = store.get("theme");
  setTheme(stored ? stored === "dark" : matchMedia("(prefers-color-scheme: dark)").matches);
  theme.addEventListener("click", () => {
    const dark = document.documentElement.dataset.theme !== "dark";
    setTheme(dark);
    store.set("theme", dark ? "dark" : "light");
  });
}

const TABS = { "/": "browse", "/index.html": "browse", "/insights": "insights", "/nas": "nas" };
const TITLES = { browse: "Browse", insights: "Insights", nas: "NAS" };
const loaded = { browse: false, insights: false, nas: false };

function showTab(name) {
  for (const id of ["browse", "insights", "nas"]) {
    const was = $(id).hidden;
    $(id).hidden = id !== name;
    if (id === name && was) fadeIn($(id));
  }
  for (const a of document.querySelectorAll(".ds-nav-item")) {
    if (a.dataset.tab === name) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  }
  $("title").textContent = TITLES[name];
  document.title = `${TITLES[name]} · Hub`;
  document.documentElement.dataset.view = name;
  if (!loaded[name]) {
    loaded[name] = true;
    if (name === "browse") startBrowse();
    if (name === "insights") loadInsights();
    if (name === "nas") loadNas();
  }
}

function route() {
  showTab(TABS[location.pathname] || "browse");
}

for (const a of document.querySelectorAll(".ds-nav-item")) {
  a.addEventListener("click", (event) => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
    event.preventDefault();
    if (location.pathname !== a.getAttribute("href")) history.pushState(null, "", a.getAttribute("href"));
    route();
  });
}
window.addEventListener("popstate", route);

/// The state the page opened on (?state=), or null.
const STATES = ["transcript", "annotation", "appshot", "insights", "nas"];
const openState = (() => {
  const s = new URLSearchParams(location.search).get("state");
  return STATES.includes(s) ? s : null;
})();
function markReady(state) {
  if (state) document.documentElement.dataset.state = state;
  document.documentElement.setAttribute("data-ready", "");
}

// ---- Browse: filters --------------------------------------------------------------------------------

const browse = {
  page: 1,
  pages: 1,
  loading: false,
  total: 0,
  selected: null,
  shown: [],
  searching: false,
  listSequence: 0,
  detailSequence: 0,
  listAbort: null,
  first: true,
};

/// The filter values. q, from and to live in their inputs; the rail rows set the rest.
const filters = { kind: "all", source: "", mode: "", audio: "", within: "" };

/// The When presets: a window back from now, sent as since=<ISO time>.
const WITHIN = { "24h": 24, "7d": 24 * 7, "30d": 24 * 30 };

// The limits of src/viewer.ts. A filter outside them is caught here, so no request is refused.
const MAX_Q_LENGTH = 200;
const MAX_Q_WORDS = 16;
const MIN_YEAR = 2000;
const MAX_YEAR = 2100;
const MIN_DAY = "2000-01-01";
const MAX_DAY = "2100-12-31";
const DAY = /^(\d{4,})-(\d{2})-(\d{2})$/;
/// The words of a search, as the server counts them (search.ts tokens).
const words = (q) =>
  q
    .normalize("NFC")
    .toLowerCase()
    .match(/[\p{L}\p{N}'’]+/gu) ?? [];

/// Why a date input cannot be sent, or null. A real date in the years 2000 to 2100 passes.
function dateProblem(input) {
  if (input.validity.badInput) return "is not a full, real date";
  const v = input.value;
  if (!v) return null;
  const m = DAY.exec(v);
  if (!m) return "is not a full, real date";
  const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])];
  const t = new Date(Date.UTC(y, mo - 1, d));
  if (t.getUTCFullYear() !== y || t.getUTCMonth() !== mo - 1 || t.getUTCDate() !== d)
    return "is not a full, real date";
  if (y < MIN_YEAR || y > MAX_YEAR) return `must be from ${MIN_DAY} to ${MAX_DAY}`;
  return null;
}

/// Check the search and the dates before a request. Each problem shows next to its field.
/// Returns the problems, or an empty list when the filters can be sent.
function filterProblems() {
  const problems = [];
  const q = $("q").value.trim();
  const n = words(q).length;
  let qNote = "";
  if (q.length > MAX_Q_LENGTH) qNote = `A search can have at most ${MAX_Q_LENGTH} characters. This one has ${q.length}.`;
  else if (n > MAX_Q_WORDS) qNote = `A search can have at most ${MAX_Q_WORDS} words. This one has ${n}.`;
  const dateNotes = [];
  for (const [id, label] of [
    ["from", "From"],
    ["to", "To"],
  ]) {
    const why = dateProblem($(id));
    if (why) dateNotes.push(`${label} ${why}.`);
  }
  const from = $("from").value;
  const to = $("to").value;
  if (!dateNotes.length && from && to && from > to) dateNotes.push("From must not be after To.");
  for (const [id, text] of [
    ["q-note", qNote],
    ["date-note", dateNotes.join(" ")],
  ]) {
    $(id).textContent = text;
    $(id).hidden = !text;
    if (text) problems.push(text);
  }
  return problems;
}

/// The list that the filter values ask for: "items" (/api/items) or "records" (/api/records).
/// An explicit Annotations or App shots choice wins over any transcript filter. Pure, so
/// test/viewer-app.test.ts runs it from this file.
function listOf({ kind, q = "", source = "", mode = "", audio = "" }) {
  if (kind === "annotation" || kind === "appshot") return "items";
  if (kind === "transcript" || q.trim() || source || mode || audio) return "records";
  return "items";
}
// end listOf

const values = () => ({ ...filters, q: $("q").value });
const transcriptsOnly = () => listOf(values()) === "records";
const trailKind = () => filters.kind === "annotation" || filters.kind === "appshot";

/// The dates and the When window, as list parameters.
function timeParams(p) {
  for (const id of ["from", "to"]) {
    const v = $(id).value;
    if (v) p.set(id, v);
  }
  if (WITHIN[filters.within]) p.set("since", new Date(Date.now() - WITHIN[filters.within] * 3_600_000).toISOString());
}

/// The parameters of /api/items: the kind, the dates and the page.
function itemParams() {
  const p = new URLSearchParams();
  if (filters.kind !== "all") p.set("kind", filters.kind);
  timeParams(p);
  if (browse.page > 1) p.set("page", String(browse.page));
  return p;
}

function recordParams() {
  const p = new URLSearchParams();
  const q = $("q").value.trim();
  if (q) p.set("q", q);
  for (const id of TRANSCRIPT_FILTERS) if (filters[id]) p.set(id, filters[id]);
  timeParams(p);
  if (!q && browse.page > 1) p.set("page", String(browse.page));
  return p;
}

/// The transcript filters only apply to transcripts: with Annotations or App shots chosen they
/// are off and empty, and setting one of them while Everything is chosen moves the kind to
/// Transcripts.
function syncKind(changed) {
  if (changed === "kind" && trailKind()) {
    $("q").value = "";
    for (const id of TRANSCRIPT_FILTERS) filters[id] = "";
  }
  if (changed !== "kind" && filters.kind !== "transcript" && transcriptsOnly()) filters.kind = "transcript";
  $("q").disabled = trailKind();
  $("q").placeholder = trailKind()
    ? "Search covers transcripts only"
    : facets.data
      ? `Search ${number(facets.data.kinds.transcript)} transcripts`
      : "Search transcripts";
}

function setFilter(key, value) {
  filters[key] = value;
  if (key === "within" && value) {
    $("from").value = "";
    $("to").value = "";
  }
  refilter(key);
}

/// One rail row: a toggle with its label and count.
function facetRow(key, option, disabled) {
  const pressed = filters[key] === option.value;
  return h(
    "button",
    {
      class: `facet-row${option.kind ? ` k-${option.kind}` : ""}`,
      type: "button",
      "aria-pressed": String(pressed),
      disabled,
      onclick: () => setFilter(key, option.value),
    },
    option.kind ? h("span", { class: "facet-dot" }, svg(option.kind)) : h("span", { class: "facet-dot plain" }),
    h("span", { class: "facet-label", text: option.label }),
    typeof option.n === "number" ? h("span", { class: "facet-n", text: number(option.n) }) : null,
  );
}

function drawRail() {
  const f = facets.data;
  const off = trailKind();
  const rows = (id, key, options, disabled = false) =>
    $(id).querySelector(".facet-rows").replaceChildren(...options.map((o) => facetRow(key, o, disabled)));
  rows("facet-kind", "kind", [
    { value: "all", label: "Everything", n: f?.kinds?.all },
    { value: "transcript", label: "Transcripts", n: f?.kinds?.transcript, kind: "transcript" },
    { value: "annotation", label: "Annotations", n: f?.kinds?.annotation, kind: "annotation" },
    { value: "appshot", label: "App shots", n: f?.kinds?.appshot, kind: "appshot" },
  ]);
  rows(
    "facet-source",
    "source",
    [
      { value: "", label: "Any source" },
      { value: "wispr-flow", label: "Wispr Flow", n: f?.sources?.["wispr-flow"] },
      { value: "transcriber", label: "Transcriber", n: f?.sources?.transcriber },
      { value: "parley", label: "Parley", n: f?.sources?.parley },
    ],
    off,
  );
  rows(
    "facet-audio",
    "audio",
    [
      { value: "", label: "With or without" },
      { value: "1", label: "Has audio", n: f?.audio?.with },
      { value: "0", label: "Text only", n: f?.audio?.without },
    ],
    off,
  );
  const modes = Array.isArray(f?.modes) ? f.modes : [];
  rows(
    "facet-mode",
    "mode",
    [
      { value: "", label: "Any mode" },
      ...modes.map((m) => ({ value: m.mode, label: m.mode, n: m.n })),
      { value: "none", label: "No mode", n: f?.no_mode },
    ],
    off,
  );
  rows("facet-when", "within", [
    { value: "", label: "Any time" },
    { value: "24h", label: "Last 24 hours" },
    { value: "7d", label: "Last 7 days" },
    { value: "30d", label: "Last 30 days" },
  ]);
}

// ---- Browse: the list -----------------------------------------------------------------------------

/// An app shot's title as a person reads it: a page's host and path, not the raw URL.
function shotTitle(title, url, app) {
  const address = url || title || "";
  if (address.startsWith("data:text/html")) return "Inline HTML page";
  if (address.startsWith("data:")) return "Inline data page";
  if (url) {
    try {
      const u = new URL(url);
      if (u.hostname) return u.hostname.replace(/^www\./, "") + (u.pathname !== "/" ? u.pathname : "");
    } catch {
      // Not a URL: the window title below.
    }
  }
  return title || app || "Untitled window";
}

const fileUrl = (sha) => `/files/${encodeURIComponent(sha)}`;

function kindChip(kind) {
  return h("span", { class: `kchip k-${kind}` }, svg(kind), KIND[kind].label);
}

/// The time, app, source and audio of a row.
function rowMeta(item) {
  const app = appName(item.app);
  const audio = item.kind === "transcript" && item.has_audio;
  return h(
    "span",
    { class: "row-meta" },
    h("span", { class: "row-time", text: clock(item.at) }),
    app ? h("span", { text: app }) : h("span", { class: "muted", text: "No app" }),
    item.source ? h("span", { text: SOURCE[item.source] || item.source }) : null,
    item.mode ? h("span", { class: "muted", text: item.mode }) : null,
    item.status && item.status !== "done" ? h("span", { class: "muted", text: item.status }) : null,
    audio ? h("span", { class: "row-audio", title: "Has audio" }, svg("audio"), length(item.duration_seconds)) : null,
  );
}

function thumb(sha) {
  if (!sha) return h("span", { class: "thumb none" });
  const img = h("img", { class: "thumb", src: fileUrl(sha), alt: "", loading: "lazy" });
  img.addEventListener("error", () => img.replaceWith(h("span", { class: "thumb none" })));
  return img;
}

/// One row of the list. item has the /api/items shape; a search hit also has a snippet.
function row(item) {
  let body;
  if (item.kind === "transcript") {
    let text;
    if (item.snippet && typeof item.snippet.text === "string")
      text = h("p", { class: "row-text" }, marked(item.snippet.text, item.snippet.marks));
    else if (item.preview) text = h("p", { class: "row-text", text: item.preview });
    else text = h("p", { class: "row-text is-empty", text: "No text" });
    body = h("div", { class: "row-body" }, rowMeta(item), text);
  } else if (item.kind === "annotation") {
    const facts = [
      length(item.duration_seconds),
      typeof item.marks === "number" ? `${number(item.marks)} ${item.marks === 1 ? "mark" : "marks"}` : null,
      typeof item.files === "number" ? `${number(item.files)} ${item.files === 1 ? "file" : "files"}` : null,
    ].filter(Boolean);
    body = h(
      "div",
      { class: "row-media" },
      thumb(item.image_sha256),
      h(
        "div",
        { class: "row-body" },
        h("span", { class: "row-title" }, kindChip("annotation"), h("span", { text: item.title || "Annotation" })),
        rowMeta(item),
        item.preview ? h("p", { class: "row-text quote", text: item.preview }) : null,
        facts.length ? h("span", { class: "row-facts", text: facts.join(" · ") }) : null,
      ),
    );
  } else {
    body = h(
      "div",
      { class: "row-media" },
      thumb(item.image_sha256),
      h(
        "div",
        { class: "row-body" },
        h("span", { class: "row-title" }, kindChip("appshot"), h("span", { text: shotTitle(item.title, item.url, item.app) })),
        rowMeta(item),
      ),
    );
  }
  return h(
    "button",
    {
      class: `row k-${item.kind}`,
      type: "button",
      role: "option",
      "data-id": item.id,
      "aria-selected": String(browse.selected === item.id),
      onclick: () => select(item),
    },
    body,
  );
}

/// A /api/records row in the /api/items shape.
const fromRecord = (r) => ({
  kind: "transcript",
  id: r.recording_id,
  at: r.recorded_at,
  app: r.app,
  source: r.source,
  mode: r.mode,
  status: r.status,
  has_audio: r.has_audio,
  duration_seconds: r.duration_seconds,
  preview: r.preview,
  snippet: r.snippet,
});

function resultLine(parts) {
  $("count").replaceChildren(...parts);
}

async function loadList() {
  const sequence = ++browse.listSequence;
  browse.listAbort?.abort();
  const list = $("records");
  $("previous").disabled = true;
  $("next").disabled = true;
  if (filterProblems().length) {
    // No request: the API refuses these filters. The notes next to the fields say why.
    browse.loading = false;
    resultLine([]);
    $("page").textContent = "";
    list.replaceChildren(empty("Check the filters", "Fix the field marked above to search."));
    return;
  }
  const abort = new AbortController();
  browse.listAbort = abort;
  browse.loading = true;
  const q = $("q").value.trim();
  const trail = !transcriptsOnly();
  resultLine(["Loading…"]);
  let data;
  try {
    data = await api(trail ? `/api/items?${itemParams()}` : `/api/records?${recordParams()}`, abort.signal);
  } catch (e) {
    if (e.name === "AbortError" || sequence !== browse.listSequence) return;
    browse.loading = false;
    resultLine([]);
    $("page").textContent = "";
    list.replaceChildren(failure(`The list did not load: ${e.message}`, loadList));
    return;
  }
  if (sequence !== browse.listSequence) return;
  browse.loading = false;
  const items = (Array.isArray(data.items) ? data.items : []).map((i) => (trail ? i : fromRecord(i)));
  browse.shown = items;
  browse.total = data.total || 0;
  const searching = typeof data.query === "string";
  const filtered =
    filters.kind !== "all" || TRANSCRIPT_FILTERS.some((k) => filters[k]) || filters.within || $("from").value || $("to").value;
  resultLine(
    searching
      ? [h("strong", { text: number(browse.total) }), ` ${browse.total === 1 ? "match" : "matches"} (top 20) · best match first`]
      : [
          h("strong", { text: number(items.length) }),
          " shown on this page · ",
          `${number(browse.total)} ${filtered ? "match the filters" : "in all"}`,
          " · newest first",
        ],
  );
  const pages = searching ? 1 : Math.max(1, Math.ceil(browse.total / (data.page_size || 20)));
  browse.pages = pages;
  $("page").textContent = searching ? "" : `Page ${number(browse.page)} of ${number(pages)}`;
  $("previous").disabled = searching || browse.page <= 1;
  $("next").disabled = searching || browse.page >= pages;
  browse.searching = searching;
  // The rows name apps from the facet reply. Wait a moment for it on the first load; a later
  // reply draws the rows again (loadFacets).
  if (!facets.data && facets.loading) await Promise.race([facets.loading, new Promise((r) => setTimeout(r, 1500))]);
  if (sequence !== browse.listSequence) return;
  drawRows();
  list.scrollTop = 0;
  if (browse.first) {
    browse.first = false;
    await openFirst(items);
  }
}

/// The rows of the list, with a header for each day (none for search hits, which are in match order).
function drawRows() {
  const items = browse.shown;
  if (!items.length) {
    $("records").replaceChildren(
      browse.searching
        ? empty("No matches", "No cleaned text has these words with these filters.")
        : empty("No records match", "Clear a filter or change the dates."),
    );
    return;
  }
  const rows = [];
  let day = null;
  for (const item of items) {
    if (!browse.searching) {
      const d = validDate(item.at);
      const key = d ? dayKey(d) : "none";
      if (key !== day) {
        day = key;
        rows.push(h("div", { class: "day", role: "presentation", text: dayLabel(item.at) }));
      }
    }
    rows.push(row(item));
  }
  $("records").replaceChildren(...rows);
}

/// The first load opens a record: the kind that ?state= names, else the top row.
async function openFirst(items) {
  const kind = openState && KIND[openState] ? openState : null;
  let item = kind ? items.find((i) => i.kind === kind && (kind !== "transcript" || (i.has_audio && i.preview))) : items[0];
  if (kind && !item) {
    try {
      const path = kind === "transcript" ? "/api/records?audio=1" : `/api/items?kind=${kind}`;
      const data = await api(path);
      const first = (data.items || []).map((i) => (kind === "transcript" ? fromRecord(i) : i)).find((i) => kind !== "transcript" || i.preview);
      item = first || data.items?.[0];
    } catch {
      item = null;
    }
  }
  if (item) await select(item);
  markReady(openState);
}

function refilter(changed) {
  syncKind(changed);
  drawRail();
  browse.page = 1;
  clearTimeout(searchTimer);
  loadList();
}

let searchTimer = 0;
$("q").addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    syncKind("q");
    drawRail();
    browse.page = 1;
    loadList();
  }, 250);
});
$("q").addEventListener("keydown", (e) => {
  if (e.key === "Enter") refilter("q");
  if (e.key === "Escape") $("q").blur();
});
for (const id of ["from", "to"]) {
  $(id).addEventListener("change", () => {
    if ($(id).value) filters.within = "";
    refilter(id);
  });
  // A partial or impossible date can leave the value empty with no change event. Leaving the field
  // checks it again, so it never stays on screen while the list shows every date.
  $(id).addEventListener("blur", () => {
    if (dateProblem($(id)) || !$("date-note").hidden) refilter(id);
  });
}
$("clear").addEventListener("click", () => {
  for (const id of ["q", "from", "to"]) $(id).value = "";
  Object.assign(filters, { kind: "all", source: "", mode: "", audio: "", within: "" });
  refilter("kind");
});
$("previous").addEventListener("click", () => {
  if (browse.loading || browse.page <= 1) return;
  browse.page--;
  loadList();
});
$("next").addEventListener("click", () => {
  if (browse.loading || browse.page >= browse.pages) return;
  browse.page++;
  loadList();
});

function step(dir) {
  const i = browse.shown.findIndex((x) => x.id === browse.selected);
  const next = browse.shown[i + dir];
  if (next) {
    select(next);
    document.querySelector(`.row[data-id="${CSS.escape(next.id)}"]`)?.scrollIntoView({ block: "nearest" });
  }
}

addEventListener("keydown", (e) => {
  if ($("browse").hidden || e.metaKey || e.ctrlKey || e.altKey) return;
  if (e.target instanceof Element && e.target.matches("input, select, textarea, [contenteditable]")) return;
  if (e.key === "j") step(1);
  if (e.key === "k") step(-1);
  if (e.key === "/" && !$("q").disabled) {
    e.preventDefault();
    $("q").focus();
  }
});

async function startBrowse() {
  drawRail();
  syncKind("");
  const counts = loadFacets();
  loadList();
  await counts;
  syncKind("");
}

// ---- Detail pane --------------------------------------------------------------------------------------

/// A key-value grid. Rows with no value are left out.
function metaGrid(rows) {
  const dl = h("dl", { class: "meta" });
  for (const [k, v] of rows) if (v !== null && v !== undefined && v !== "") dl.append(h("dt", { text: k }), h("dd", {}, v));
  return dl;
}

function fieldsTable(obj) {
  return h(
    "table",
    { class: "fields" },
    h(
      "tbody",
      {},
      Object.entries(obj || {}).map(([k, v]) =>
        h(
          "tr",
          {},
          h("th", { scope: "row", text: k }),
          h("td", {
            text: v === null || v === undefined ? "Not recorded" : typeof v === "object" ? JSON.stringify(v) : String(v),
          }),
        ),
      ),
    ),
  );
}

/// Every stored field, folded away under the record.
function allFields(title, parts) {
  return h(
    "details",
    { class: "more" },
    h("summary", { text: title }),
    parts.filter(([, obj]) => obj).map(([label, obj]) => [label ? h("h4", { class: "eyebrow", text: label }) : null, fieldsTable(obj)]),
  );
}

function section(title, ...content) {
  return h("section", { class: "part" }, h("h3", { class: "eyebrow" }, title), ...content);
}

/// Why a file cannot play, in words, from a HEAD request to its route.
async function mediaProblem(src) {
  let r;
  try {
    r = await fetch(src, { method: "HEAD" });
  } catch {
    return "The audio did not load: the viewer did not answer.";
  }
  if (r.ok) return null;
  // A HEAD reply has no body, so the GET body names the error code.
  let code = "";
  try {
    const g = await fetch(src, { headers: { Range: "bytes=0-0" } });
    if (!g.ok) code = (await g.json()).error || "";
    else return null;
  } catch {
    // Keep the status only.
  }
  if (r.status === 503 && code === "nas_window") {
    const retry = Number(r.headers.get("Retry-After"));
    const until = Number.isFinite(retry) && retry > 0 ? ` Try again in ${Math.ceil(retry / 60)} min.` : "";
    return `The NAS is busy with its daily job from 10:57 to 12:00 UTC, so the audio cannot play now.${until}`;
  }
  if (r.status === 503) return "The transcripts share is not mounted, so the audio cannot play now.";
  if (code === "not_on_share") return "The audio row exists, but its FLAC is not on the share.";
  if (code === "not_stored") return "The file row exists, but the file is not in the files folder.";
  if (r.status === 404) return "The file was not found.";
  return `The file did not load (HTTP ${r.status}${code ? `, ${code}` : ""}).`;
}

/// An audio or video player with a label, and a note that says why it cannot play.
function player(tag, src, label, cls) {
  const note = h("p", { class: "note", role: "status", hidden: true });
  const el = h(tag, { controls: true, preload: "metadata", class: cls });
  el.addEventListener("error", async () => {
    const why = await mediaProblem(src);
    note.textContent = why || "The browser could not play this file.";
    note.hidden = false;
  });
  el.src = src;
  return {
    el,
    box: h("div", { class: "audio" }, label ? h("span", { class: "audio-label" }, svg("audio"), label) : null, el, note),
  };
}

function detailHead(kind, title, sub) {
  return h(
    "header",
    { class: "detail-head" },
    h("div", { class: "detail-title" }, kindChip(kind), h("h2", { text: title }), h("p", { class: "note", text: sub.filter(Boolean).join(" · ") })),
    h(
      "div",
      { class: "detail-nav" },
      h("button", { class: "btn", type: "button", title: "Previous (k)", "aria-label": "Previous record", onclick: () => step(-1) }, svg("up")),
      h("button", { class: "btn", type: "button", title: "Next (j)", "aria-label": "Next record", onclick: () => step(1) }, svg("down")),
    ),
  );
}

const reading = (text, cls, none) =>
  typeof text === "string" && text.trim()
    ? h("p", { class: `reading${cls ? ` ${cls}` : ""}`, text })
    : h("p", { class: `reading is-empty${cls ? ` ${cls}` : ""}`, text: none });

const device = (d) => (d ? [d.name, d.owner].filter(Boolean).join(" · ") : null);

function renderTranscript(data) {
  const rec = data.recording || {};
  const cleanups = Array.isArray(data.cleanups) ? data.cleanups : [];
  const transcriptions = Array.isArray(data.transcriptions) ? data.transcriptions : [];
  const clean = cleanups.at(-1);
  const raw = transcriptions.at(-1);
  const app = appName(rec.app);

  let audio;
  const sha = data.audio && data.audio.sha256;
  if (sha) {
    const info = ["FLAC", size(data.audio.bytes)];
    if (data.audio.sample_rate) info.push(`${number(data.audio.sample_rate)} Hz`);
    if (data.audio.sample_rate && data.audio.frame_count) info.push(length(data.audio.frame_count / data.audio.sample_rate));
    audio = player("audio", `/audio/${encodeURIComponent(sha)}.flac`, info.join(" · "), "player").box;
  } else {
    audio = h("p", { class: "note" }, "No audio. This take has text only: no FLAC was kept for it.");
  }

  const cleanText = () => reading(clean?.text, "", "No cleaned text. This take has no cleanup.");
  const rawText = () => reading(raw?.text, "raw", "No raw text. This take has no transcription.");
  const text = h("div", { class: "t-text", "data-region": "text" });
  const seg = h("div", { class: "seg", role: "group", "aria-label": "Text version" });
  const modes = [
    ["Cleaned", () => [cleanText()]],
    ["Raw", () => [rawText()]],
    [
      "Side by side",
      () => [
        h(
          "div",
          { class: "compare" },
          h("div", {}, h("h3", { class: "eyebrow", text: "Cleaned" }), cleanText()),
          h("div", {}, h("h3", { class: "eyebrow", text: "Raw" }), rawText()),
        ),
      ],
    ],
  ];
  const start = clean ? 0 : 1;
  modes.forEach(([label, fn], i) =>
    seg.append(
      h(
        "button",
        {
          type: "button",
          "aria-pressed": String(i === start),
          onclick: (e) => {
            for (const b of seg.querySelectorAll("button")) b.setAttribute("aria-pressed", "false");
            e.currentTarget.setAttribute("aria-pressed", "true");
            text.replaceChildren(...fn());
          },
        },
        label,
      ),
    ),
  );
  text.replaceChildren(...modes[start][1]());

  // Each text the take has, newest first, when it has more than one of a kind.
  const versions = [];
  if (cleanups.length > 1 || transcriptions.length > 1) {
    for (const c of [...cleanups].reverse())
      versions.push(textCard("Cleaned text", [c.engine, c.model, c.status, when(c.created_at)], c.text));
    for (const t of [...transcriptions].reverse())
      versions.push(
        textCard(
          "Raw transcription",
          [
            t.provider,
            t.model,
            t.model_version,
            t.detected_language,
            typeof t.processing_seconds === "number" ? `${t.processing_seconds.toFixed(1)} s to transcribe` : null,
            when(t.created_at),
          ],
          t.text,
        ),
      );
  }

  const meta = metaGrid([
    ["Time", when(rec.recorded_at)],
    ["App", app || "No app"],
    ["Bundle id", rec.app && rec.app !== app ? h("code", { text: rec.app }) : null],
    ["Source", SOURCE[rec.source] || rec.source],
    ["Mode", rec.mode || "No mode"],
    ["Status", rec.status],
    ["Language", rec.language],
    ["Length", length(rec.duration_seconds)],
    ["Words", number(wordCount(clean?.text ?? raw?.text))],
    ["Speech to text", raw ? [raw.provider, raw.model].filter(Boolean).join(" · ") : null],
    ["Cleanup", clean ? [clean.engine, clean.model].filter(Boolean).join(" · ") : null],
    ["Machine", device(data.device)],
  ]);

  return [
    detailHead("transcript", when(rec.recorded_at), [app || "No app", SOURCE[rec.source] || rec.source, length(rec.duration_seconds)]),
    h(
      "div",
      { class: "t-grid" },
      h(
        "div",
        { class: "t-main" },
        audio,
        seg,
        text,
        versions.length ? h("details", { class: "more" }, h("summary", { text: `Every text (${versions.length})` }), h("div", { class: "texts" }, versions)) : null,
        allFields("Every recording field", [
          ["", rec],
          ["Audio row", data.audio],
          ["Device", data.device],
        ]),
      ),
      h("aside", { class: "t-side" }, h("h3", { class: "eyebrow", text: "Details" }), meta),
    ),
  ];
}

function textCard(title, about, text) {
  return h(
    "div",
    { class: "textcard" },
    h("h4", { class: "eyebrow", text: title }),
    h("p", { class: "note", text: about.filter(Boolean).join(" · ") }),
    reading(text, "", "Empty text. This row holds no words."),
  );
}

/// The files of a record as links, with their size.
function fileList(files) {
  if (!files.length) return h("p", { class: "note", text: "No files were sent with this record." });
  return h(
    "ul",
    { class: "files", "data-region": "files" },
    files.map((f) =>
      h(
        "li",
        {},
        h("a", { class: "file", href: fileUrl(f.sha256), title: f.role }, svg("file"), h("span", { text: f.name }), h("span", { class: "muted", text: size(f.bytes) })),
      ),
    ),
  );
}

function image(file, alt, cls, none) {
  if (!file) return h("p", { class: "note", text: none });
  const img = h("img", { src: fileUrl(file.sha256), alt });
  img.addEventListener("error", () =>
    img.replaceWith(h("p", { class: "note", text: "The image did not load. The files folder may be busy or not mounted." })),
  );
  return h("figure", { class: cls }, img);
}

const MARK_ICON = { pin: "pin", click: "click" };

function renderAnnotation(data) {
  const a = data.annotation || {};
  const files = Array.isArray(data.files) ? data.files : [];
  const marks = (Array.isArray(a.marks) ? a.marks : []).filter((m) => m && typeof m === "object");
  const video = files.find((f) => f.role === "video");
  const audio = files.find((f) => f.role === "audio");
  const sheet = files.find((f) => f.role === "contact-sheet") || files.find((f) => f.role === "frame");
  const moments = files.filter((f) => f.role === "frame").length;

  let media = null;
  let seekable = null;
  if (video) {
    const p = player("video", fileUrl(video.sha256), null, "video");
    if (sheet) p.el.poster = fileUrl(sheet.sha256);
    p.el.dataset.region = "recording";
    media = p.box;
    seekable = p.el;
  }
  let narrationAudio = null;
  if (audio) {
    const p = player("audio", fileUrl(audio.sha256), [audio.name, length(a.duration_seconds)].filter(Boolean).join(" · "), "player");
    narrationAudio = p.box;
    seekable ??= p.el;
  }
  const seek = (ms) => {
    if (!seekable || typeof ms !== "number") return;
    try {
      seekable.currentTime = ms / 1000;
    } catch {
      // Not loaded yet: the player stays where it is.
    }
  };

  const total = typeof a.duration_seconds === "number" && a.duration_seconds > 0 ? a.duration_seconds * 1000 : null;
  let ticks = null;
  if (total && marks.some((m) => typeof m.t0 === "number")) {
    ticks = h("div", { class: "ticks", "data-region": "mark-ticks", "aria-label": "Marks on the timeline" });
    marks.forEach((m, i) => {
      if (typeof m.t0 !== "number") return;
      const b = h("button", {
        class: "tick",
        type: "button",
        title: `${length(m.t0 / 1000)} · ${m.description || m.shape || "Mark"}`,
        onclick: () => seek(m.t0),
        text: String(i + 1),
      });
      b.style.insetInlineStart = `${Math.min(100, Math.max(0, (100 * m.t0) / total)).toFixed(2)}%`;
      ticks.append(b);
    });
  }

  const narration = h(
    "section",
    { class: "narration", "data-region": "narration" },
    h("h3", { class: "eyebrow", text: "Narration" }),
    reading(a.transcript, "", "No narration. Nothing was said during this annotation."),
    narrationAudio,
  );
  const markList = h(
    "section",
    { class: "marks", "data-region": "marks" },
    h("h3", { class: "eyebrow" }, "Marks ", h("span", { class: "count", text: String(marks.length) })),
    marks.length
      ? h(
          "ol",
          { class: "mark-list" },
          marks.map((m, i) =>
            h(
              "li",
              {},
              h(
                "button",
                { class: "mark", type: "button", onclick: () => seek(m.t0) },
                h("span", { class: "mark-n", text: String(i + 1) }),
                h("span", { class: "mark-shape" }, svg(MARK_ICON[m.shape] || "drawing")),
                h(
                  "span",
                  { class: "mark-text" },
                  h("span", { class: "mark-desc", text: m.description || m.id || "Mark" }),
                  m.on ? h("span", { class: "mark-on", text: `${m.shape || "mark"} on ${m.on}` }) : null,
                ),
                h("span", { class: "mark-t", text: typeof m.t0 === "number" ? length(m.t0 / 1000) : "" }),
              ),
            ),
          ),
        )
      : h("p", { class: "note empty-marks", text: "No marks. Nothing was drawn or clicked during this annotation." }),
  );
  const sheetFigure = sheet
    ? (() => {
        const fig = image(sheet, `The contact sheet of the annotation in ${a.app || "an app"}`, "sheet");
        if (fig.tagName === "FIGURE") {
          fig.dataset.region = "contact-sheet";
          fig.append(h("figcaption", { text: `Contact sheet · ${number(moments || 1)} ${moments === 1 || !moments ? "moment" : "moments"}` }));
        }
        return fig;
      })()
    : h("p", { class: "note", text: "No contact sheet was sent." });

  const { marks: _marks, ...rest } = a;
  return [
    detailHead("annotation", a.window_title || "Annotation", [when(a.created_at), a.app]),
    h(
      "div",
      { class: "a-wrap" },
      h(
        "div",
        { class: `a-grid${media ? "" : " no-video"}` },
        h("div", { class: "a-media" }, media, ticks, sheetFigure),
        h("div", { class: "a-side" }, narration, markList),
      ),
      h(
        "div",
        { class: "a-foot" },
        h("div", {}, h("h3", { class: "eyebrow", text: "Files" }), fileList(files)),
        h(
          "div",
          {},
          h("h3", { class: "eyebrow", text: "Details" }),
          metaGrid([
            ["Time", when(a.created_at)],
            ["App", a.app],
            ["Bundle id", a.bundle_id ? h("code", { text: a.bundle_id }) : null],
            ["Window", a.window_title],
            ["Length", length(a.duration_seconds)],
            ["Machine", device(data.device)],
          ]),
        ),
      ),
      allFields("Every annotation field", [
        ["", rest],
        ["Device", data.device],
      ]),
    ),
  ];
}

function renderAppShot(data) {
  const s = data.app_shot || {};
  const files = Array.isArray(data.files) ? data.files : [];
  const file = files.find((f) => f.role === "image");
  const withheld = s.withheld || s.image_withheld;
  const shot = image(
    file,
    `The window of ${s.app || "the app"}: ${s.title || "untitled"}`,
    "shot",
    withheld ? `No image: withheld (${withheld}).` : "No image was sent with this app shot.",
  );
  if (shot.tagName === "FIGURE") shot.dataset.region = "shot-image";
  const sizeCell = file ? h("span", { text: size(file.bytes) }) : null;
  const img = shot.querySelector?.("img");
  if (img && sizeCell)
    img.addEventListener("load", () => {
      sizeCell.textContent = `${img.naturalWidth} × ${img.naturalHeight} · ${size(file.bytes)}`;
    });
  const outlineLines = typeof s.outline === "string" && s.outline ? s.outline.split("\n").length : 0;
  const texts = [];
  if (s.selection) texts.push(section("Selection", reading(s.selection, "", "")));
  if (s.document) texts.push(section("Document", h("p", { class: "reading raw", text: s.document })));
  if (s.outline)
    texts.push(
      h(
        "details",
        { class: "more" },
        h("summary", { text: `Outline · ${number(outlineLines)} ${outlineLines === 1 ? "line" : "lines"} of the accessibility tree` }),
        h("pre", { class: "outline", text: s.outline }),
      ),
    );
  else texts.push(h("p", { class: "note", text: "No outline: the window gave no text." }));
  return [
    detailHead("appshot", shotTitle(s.title, s.url, s.app), [when(s.taken_at), s.app]),
    h(
      "div",
      { class: "s-grid" },
      h("div", { class: "s-main" }, shot, ...texts, section("Files", fileList(files))),
      h(
        "aside",
        { class: "t-side" },
        h("h3", { class: "eyebrow", text: "Details" }),
        metaGrid([
          ["Time", when(s.taken_at)],
          ["App", s.app],
          ["Bundle id", s.bundle_id ? h("code", { text: s.bundle_id }) : null],
          ["URL", s.url ? h("code", { class: "wrap", text: s.url }) : null],
          ["Window title", s.title],
          ["Image", sizeCell],
          ["Outline", outlineLines ? `${number(outlineLines)} lines` : null],
          ["Machine", device(data.device)],
        ]),
      ),
    ),
    allFields("Every app shot field", [
      ["", s],
      ["Device", data.device],
    ]),
  ];
}

const DETAIL = {
  transcript: { path: "/api/records/", label: "recording", render: renderTranscript },
  annotation: { path: "/api/annotations/", label: "annotation", render: renderAnnotation },
  appshot: { path: "/api/appshots/", label: "app shot", render: renderAppShot },
};

async function select(item) {
  browse.selected = item.id;
  for (const b of document.querySelectorAll("#records .row")) b.setAttribute("aria-selected", String(b.dataset.id === item.id));
  const sequence = ++browse.detailSequence;
  const detail = $("detail");
  const kind = DETAIL[item.kind];
  detail.replaceChildren(h("p", { class: "loading", text: `Loading the ${kind.label}…` }));
  if (matchMedia("(max-width: 800px)").matches) detail.scrollIntoView({ block: "start" });
  try {
    const data = await api(`${kind.path}${encodeURIComponent(item.id)}`);
    if (sequence !== browse.detailSequence) return;
    const wrap = h("div", { class: "detail-inner" }, kind.render(data));
    detail.replaceChildren(wrap);
    detail.scrollTop = 0;
    fadeIn(wrap);
  } catch (e) {
    if (sequence !== browse.detailSequence) return;
    detail.replaceChildren(failure(`The ${kind.label} did not load: ${e.message}`, () => select(item)));
  }
}

// ---- Insights ---------------------------------------------------------------------------------------

function stat(label, value, sub) {
  return h(
    "div",
    { class: "stat" },
    h("span", { class: "stat-label", text: label }),
    h("span", { class: "stat-value", text: value }),
    sub ? h("span", { class: "stat-sub", text: sub }) : null,
  );
}

function barCard(title, rows, key, formula) {
  const sorted = [...rows].sort((a, b) => b[key] - a[key]).slice(0, 12);
  const max = sorted.length ? sorted[0][key] : 0;
  return h(
    "section",
    { class: "card" },
    h("h2", { class: "card-title", text: title }),
    h(
      "ul",
      { class: "bars" },
      sorted.map((r) => {
        const bar = h("span", { class: "bar" });
        bar.style.width = `${max > 0 ? Math.max(1, (100 * r[key]) / max).toFixed(1) : 0}%`;
        return h(
          "li",
          {},
          h("span", { class: "bar-label", text: r.name, title: r.app || "No app" }),
          h("span", { class: "bar-track" }, bar),
          h("span", { class: "bar-n", text: number(r[key]) }),
        );
      }),
    ),
    rows.length > sorted.length ? h("p", { class: "note", text: `${number(rows.length - sorted.length)} more apps not shown` }) : null,
    h("p", { class: "note formula", text: formula }),
  );
}

async function loadInsights() {
  const body = $("insights-body");
  body.replaceChildren(h("p", { class: "loading", text: "Counting every take…" }));
  let data;
  try {
    data = await api("/api/insights");
  } catch (e) {
    body.replaceChildren(failure(`Insights did not load: ${e.message}`, loadInsights));
    markReady(openState);
    return;
  }
  if (!data.takes || !data.takes.value) {
    body.replaceChildren(empty("No takes yet", "The database has no recordings to count."));
    markReady(openState);
    return;
  }
  const wpm = data.words_per_minute;
  const rows = (data.apps && data.apps.rows) || [];
  body.replaceChildren(
    h(
      "div",
      { class: "stats", "data-region": "insights" },
      stat("Words per minute", wpm.value === null ? "No value" : number(wpm.value), `${wpm.formula}: ${number(wpm.words)} words in ${number(wpm.seconds)} s`),
      stat("Total words dictated", number(data.total_words.value), data.total_words.formula),
      stat("Takes", number(data.takes.value), `${number(data.takes.days)} days with a take. ${data.takes.formula}`),
    ),
    rows.length
      ? h("div", { class: "card-grid" }, barCard("Takes per app", rows, "takes", data.apps.formula), barCard("Words per app", rows, "words", data.apps.formula))
      : empty("No apps", "No take names an app."),
    h("p", { class: "note", text: `Computed ${when(data.computed_at)}. The numbers are kept for 1 min.` }),
  );
  fadeIn(body);
  markReady(openState);
}

// ---- NAS --------------------------------------------------------------------------------------------

const isUnavailable = (v) => typeof v === "object" && v !== null && v.unavailable === true;
const isObject = (v) => typeof v === "object" && v !== null && !Array.isArray(v);
/// The reason for a part the status file does not have. Each such part shows as unavailable.
const MISSING = { unavailable: true, reason: "not in the status file" };

/// One table cell, labeled for the phone layout. content is a string, a node or a list of them.
function cell(label, content) {
  return h("td", { "data-label": label }, h("div", {}, (Array.isArray(content) ? content : [content]).map((c) => (c instanceof Node ? c : String(c ?? "")))));
}

/// A value, or "Unavailable" with its reason. A part the file lacks, or one that cannot be drawn,
/// is unavailable too, so one bad part never hides the rest of the NAS view.
function value(v, show) {
  if (v === undefined) return value(MISSING);
  if (isUnavailable(v)) return h("span", { class: "unavail" }, "Unavailable", h("small", { class: "sub", text: v.reason || "no reason given" }));
  if (v === null) return h("span", { class: "unavail", text: "None" });
  try {
    return show(v);
  } catch {
    return value({ unavailable: true, reason: "has an unexpected shape in the status file" });
  }
}

const withSub = (main, sub, cls) => h("span", { class: cls }, main, h("small", { class: "sub", text: sub }));
const timeWithAgo = (s) => withSub(when(s), ago(s));

function backupCell(b) {
  if (isUnavailable(b)) return value(b);
  if (b && typeof b === "object" && "trace_db" in b) {
    return h(
      "span",
      {},
      [
        ["Trace database", b.trace_db],
        ["Token Gateway", b.gateway],
      ].map(([label, part]) => h("div", {}, `${label}: `, value(part, (p) => withSub(p.name, `${when(p.modified)} · ${ago(p.modified)}`)))),
    );
  }
  return value(b, (m) => {
    const bits = [when(m.created_at), ago(m.created_at), size(m.bytes)];
    if (m.match === true) bits.push("sha256 matches the manifest");
    if (m.match === false) bits.push("sha256 does not match the manifest");
    const s = withSub(m.name || m.day || "Backup", bits.join(" · "));
    if (m.match !== true && m.match !== false)
      // The backup file could not be read, so its SHA-256 is not checked.
      s.append(h("span", { class: "check" }, "sha256 check: ", value(m.match ?? MISSING, () => h("span", { class: "unavail", text: "Unknown" }))));
    return s;
  });
}

function table(labels, rows) {
  return h(
    "div",
    { class: "card table-card" },
    h("table", { class: "table stack" }, h("thead", {}, h("tr", {}, labels.map((l) => h("th", { text: l })))), h("tbody", {}, rows)),
  );
}

function sharesTable(shares) {
  const labels = ["Share", "Files", "Bytes", "Newest write", "Newest backup", "Snapshots"];
  return table(
    labels,
    shares.map((share) => {
      const s = isObject(share) ? share : {};
      const source = s.totals_source;
      return h(
        "tr",
        {},
        cell(labels[0], [
          h("strong", { text: s.name || "Unnamed share" }),
          h("small", { class: "sub", text: source && source.generated ? `Totals from ${source.file}, ${source.age_hours} h old` : "No totals file time" }),
        ]),
        cell(labels[1], value(s.files, (n) => h("span", { class: "num", text: number(n) }))),
        cell(labels[2], value(s.bytes, (n) => withSub(size(n), `${number(n)} bytes`, "num"))),
        cell(labels[3], value(s.newest_write, timeWithAgo)),
        cell(labels[4], backupCell(s.newest_backup)),
        cell(
          labels[5],
          value(s.snapshots, (sn) =>
            h(
              "span",
              {},
              `${number(sn.count)} ${sn.count === 1 ? "snapshot" : "snapshots"}`,
              h("small", { class: "sub", text: sn.newest ? `Newest ${when(sn.newest)} · ${ago(sn.newest)}` : "No snapshot" }),
              h("small", { class: "sub", text: `From the DSM ${sn.from === "api" ? "API list" : "snapshot folders"}` }),
            ),
          ),
        ),
      );
    }),
  );
}

/// A newest database copy older than this turns the banner red. nas-status.ts uses the same limit.
const BACKUP_MAX_HOURS = 26;

/// The age of the newest database copy now, from its created_at against this page's clock, so a
/// status file that is itself old still turns red. Unavailable when the file gives no valid time.
function backupAgeNow(s) {
  const age = isObject(s.backup_age) ? s.backup_age : MISSING;
  if (isUnavailable(age)) return age;
  const share = Array.isArray(s.shares) ? s.shares.find((x) => isObject(x) && x.name === "transcripts") : undefined;
  const created = age.newest_created_at ?? (isObject(share?.newest_backup) ? share.newest_backup.created_at : undefined);
  const made = typeof created === "string" ? Date.parse(created) : NaN;
  if (!Number.isFinite(made)) return { unavailable: true, reason: "the status file gives no valid creation time" };
  const hours = (Date.now() - made) / 3_600_000;
  // The file's own alarm state must be readable for a green banner. An age this page computes as
  // over the limit stays red even then, because that cause is known without the file's flag.
  const readable = typeof age.backup_stale === "boolean" && typeof age.newest_created_at === "string";
  if (!readable && hours <= BACKUP_MAX_HOURS) return { unavailable: true, reason: "the status file gives no valid backup alarm state" };
  return { hours, day: age.day, flagged: age.backup_stale === true };
}

const hoursText = (n) => `${Math.round(n * 10) / 10} h`;

function dropText(d) {
  if (d.kind === "manifest")
    return `${d.table}: ${number(d.count)} in the ${d.day} manifest, below ${number(d.highest)} in the earlier ${d.highest_day} manifest (${number(d.highest - d.count)} fewer)`;
  return `${d.table}: ${number(d.live)} live, ${number(d.highest)} in a backup manifest (${number(d.highest - d.live)} fewer)`;
}

/// The alarm banner. It is red when a count dropped (the high-water alarm) or when the newest
/// database copy is over 26 hours old, and it names each cause that fired. It is unknown when no
/// cause fired and a state cannot be read. Only then is it green.
function alarmBanner(s) {
  let hw = isObject(s.high_water) ? s.high_water : MISSING;
  // Only a boolean alarm is a verified state. A missing or malformed alarm is unknown.
  if (!isUnavailable(hw) && typeof hw.alarm !== "boolean") hw = { unavailable: true, reason: "the status file gives no alarm state" };
  const age = backupAgeNow(s);
  const stale = !isUnavailable(age) && (age.hours > BACKUP_MAX_HOURS || age.flagged);
  const highWater = !isUnavailable(hw) && hw.alarm === true;

  if (highWater || stale) {
    const causes = [highWater && "a count dropped below a backup", stale && "the newest backup is old"].filter(Boolean);
    return h(
      "div",
      { class: "banner alarm", role: "alert" },
      h("strong", { text: `Alarm: ${causes.join(", and ")}` }),
      highWater
        ? h(
            "div",
            { class: "cause" },
            h("strong", { text: "High-water alarm: a count is below an earlier backup" }),
            (Array.isArray(hw.drops) ? hw.drops.filter(isObject) : []).map((d) => h("div", { text: dropText(d) })),
          )
        : null,
      stale
        ? h(
            "div",
            { class: "cause" },
            h("strong", { text: `Backup age alarm: the newest copy is ${hoursText(age.hours)} old` }),
            h("div", { text: `The newest database copy${age.day ? ` (${age.day})` : ""} is over ${BACKUP_MAX_HOURS} hours old at this page's time.` }),
          )
        : null,
      isUnavailable(hw) ? h("div", { text: `High-water alarm: unknown. ${hw.reason || "no reason given"}` }) : null,
      isUnavailable(age) ? h("div", { text: `Backup age: unknown. ${age.reason || "no reason given"}` }) : null,
    );
  }
  if (isUnavailable(hw) || isUnavailable(age)) {
    return h(
      "div",
      { class: "banner unknown" },
      h("strong", { text: "Alarm state: unknown" }),
      isUnavailable(hw) ? h("div", { text: `High-water alarm: ${hw.reason || "no reason given"}` }) : null,
      isUnavailable(age) ? h("div", { text: `Backup age: ${age.reason || "no reason given"}` }) : null,
    );
  }
  const m = hw.manifests || {};
  return h(
    "div",
    { class: "banner ok" },
    h("strong", { text: "Alarms off" }),
    h("div", {
      text: `High-water alarm: off. No count is below an earlier count in ${number(m.in_db)} manifests in db/ and ${number(m.in_superseded)} in db/superseded.`,
    }),
    h("div", { text: `Backup age alarm: off. The newest copy is ${hoursText(age.hours)} old, within ${BACKUP_MAX_HOURS} hours.` }),
  );
}

function countsTable(database, hw) {
  const labels = ["Table", "Live rows", "Highest in a backup"];
  const counts = isObject(database.counts) ? database.counts : MISSING;
  if (isUnavailable(counts)) return table(labels, [h("tr", {}, cell(labels[0], "All tables"), cell(labels[1], value(counts)), cell(labels[2], "—"))]);
  if (!isObject(hw)) hw = MISSING;
  const highest = isUnavailable(hw) ? null : isObject(hw.highest) ? hw.highest : {};
  return table(
    labels,
    Object.entries(counts).map(([name, n]) =>
      h(
        "tr",
        {},
        cell(labels[0], name),
        cell(labels[1], h("span", { class: "num", text: number(n) })),
        cell(
          labels[2],
          highest === null
            ? value(hw)
            : typeof highest[name] === "number"
              ? h("span", { class: "num", text: number(highest[name]) })
              : h("span", { class: "sub", text: "Not in the manifests" }),
        ),
      ),
    ),
  );
}

/// A stat card whose value comes from value(): the main text and a small line under it.
function nasStat(label, content) {
  return h("div", { class: "stat" }, h("span", { class: "stat-label", text: label }), h("div", { class: "stat-value" }, content));
}

function block(title, ...content) {
  return h("section", { class: "block" }, h("h2", { class: "card-title", text: title }), ...content);
}

async function loadNas() {
  const body = $("nas-body");
  body.replaceChildren(h("p", { class: "loading", text: "Reading the NAS status file…" }));
  let data;
  try {
    data = await api("/api/nas");
  } catch (e) {
    body.replaceChildren(failure(`The NAS status did not load: ${e.message}`, loadNas));
    markReady(openState);
    return;
  }
  if (!isObject(data)) body.replaceChildren(failure("The NAS status did not load: the reply is not an object.", loadNas));
  else if (!data.available) body.replaceChildren(empty("No NAS status yet", data.message || "The NAS status job has not run yet."));
  else {
    try {
      body.replaceChildren(...nasParts(data));
    } catch (e) {
      // The file parsed but a part could not be drawn. Show the error state, never "Reading…".
      body.replaceChildren(failure(`The NAS status file could not be shown: ${e.message || "an unexpected shape"}`, loadNas));
    }
  }
  fadeIn(body);
  markReady(openState);
}

/// The NAS view of one status file. A part the file lacks shows as unavailable.
function nasParts(data) {
  const s = data.status;
  if (!isObject(s)) throw new Error("the file holds no status object");
  const database = isObject(s.database) ? s.database : {};
  const checked = s.checked_at ? `Checked ${when(s.checked_at)} (${ago(s.checked_at)}).` : "The check time is not in the status file.";
  const list = Array.isArray(s.unavailable) ? s.unavailable.filter(isObject) : [];
  return [
    alarmBanner(s),
    h("p", { class: "note", text: `${checked} The daily status job writes this file after 07:30 Central. A page load never touches the NAS.` }),
    h(
      "div",
      { class: "stats", "data-region": "nas" },
      nasStat(
        "Backup age",
        value(s.backup_age, (a) => {
          // The age now, from created_at, never only the hours the file was written with.
          const now = backupAgeNow(s);
          return withSub(
            isUnavailable(now) ? `${a.hours} h` : hoursText(now.hours),
            `Newest copy ${a.day}, made ${when(a.newest_created_at)}`,
            !isUnavailable(now) && now.hours > BACKUP_MAX_HOURS ? "stale" : undefined,
          );
        }),
      ),
      nasStat(
        "Last client sync",
        value(database.last_sync, (l) => withSub(`${l.hours_ago} h ago`, `${when(l.time)} · from ${l.from === "state_file" ? "last-sync.json" : "the hub log"}`)),
      ),
      nasStat(
        "Newest recording",
        value(database.newest_recorded_at, (t) => withSub(ago(t), when(t))),
      ),
    ),
    block(
      "Shares",
      !Array.isArray(s.shares)
        ? value(s.shares ?? MISSING, () => h("span", { class: "unavail", text: "Unavailable: not a list" }))
        : s.shares.length
          ? sharesTable(s.shares)
          : empty("No shares", ""),
    ),
    block("Database counts", countsTable(database, s.high_water)),
    list.length
      ? block(`Unavailable fields (${list.length})`, table(["Field", "Reason"], list.map((u) => h("tr", {}, cell("Field", u.field), cell("Reason", u.reason)))))
      : block("Unavailable fields", h("p", { class: "note", text: "None. The job read every field." })),
    block(
      "Trace runs",
      h("p", {}, "The trace runs and their NAS copies are on the traces page: ", h("a", { href: "https://traces.lascari.dev", text: "Open traces.lascari.dev" })),
    ),
    h("p", { class: "note", text: `Status file written ${when(data.file_time)}.` }),
  ];
}

// ---- Start ------------------------------------------------------------------------------------------

initShell();
if (openState === "insights" || openState === "nas") history.replaceState(null, "", `/${openState}${location.search}`);
route();
if (!loaded.browse) loadFacets();
