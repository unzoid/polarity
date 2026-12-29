// The snapshot serves every title and every connection. Selection history
// belongs to this tab and is never part of a request.
const join = (parts) => parts.filter(Boolean).join("  ·  ");
const labels = {
  director: "Director or creator", cast: "Also starring", studio: "Studio or network",
  genre: "More in", year: "Also from",
};
const reasonText = (r) => labels[r?.kind] ? labels[r.kind] + " · " + r.value : "";
const year = (item) => item.releaseInfo?.slice(0, 4);
const genres = (item) => item.genres?.slice(0, 3).join(", ");
const formatName = (type) => type === "movie" ? "Movies" : "Series";
const items = (page) => page.metas.map(m => ({ ...m, runtime: page.runtimes?.[m.id] }));

export async function mount(doc, request = fetch) {
  const el = (id) => doc.getElementById(id);
  const make = (tag, text) => {
    const node = doc.createElement(tag);
    if (text) node.textContent = text;
    return node;
  };
  const button = (text, action, css) => {
    const node = make("button", text);
    node.type = "button";
    node.onclick = action;
    if (css) node.className = css;
    return node;
  };
  const json = async (path, signal) => {
    const result = await request("./" + path, { signal });
    if (!result.ok) throw new Error("Request failed");
    return result.json();
  };

  let manifest, type, shelf, rows = [], trail = [], links = [], linkPage = 0;
  let listing, selection, timer;
  const status = (message, retry) => {
    el("status").hidden = !message;
    el("status").replaceChildren(message);
    if (retry) el("status").append(button("Try again", retry));
  };
  const current = () => trail.at(-1)?.item;
  const selected = (parent, id) => {
    for (const b of el(parent).children) b.setAttribute("aria-pressed", String(b.value === id));
  };

  function setType(nextType) {
    type = nextType;
    selected("types", type);
    const lists = manifest.catalogs.filter(c => c.type === type && !c.extra?.some(e => e.isRequired));
    const filters = lists.find(c => c.id === "trending")?.extra ?? [];
    const options = filters.find(e => e.name === "genre")?.options ?? [];
    el("genre").replaceChildren(...["", ...options].map(g => {
      const o = make("option", g || "All genres");
      o.value = g;
      return o;
    }));
    el("genre").hidden = options.length === 0;
    const order = ["trending", "short", "timecapsule", "crossovers", "gems", "new", "classics", "top_rated", "popular"];
    lists.sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
    el("shelves").replaceChildren(...lists.map(c => {
      const b = button(c.name, () => {
        shelf = c;
        el("query").value = "";
        load();
      });
      b.value = c.id;
      return b;
    }));
    shelf = lists[0];
    return load();
  }

  function showLinks() {
    const panel = el("paths");
    const visible = links.slice(linkPage, linkPage + 4);
    panel.replaceChildren(...visible.map(({ item, reason }) => {
      const b = button("", () => visit(item, reason), "path");
      const title = make("strong", item.name);
      title.append(make("small", year(item)));
      b.append(make("span", reason), title);
      return b;
    }));
    el("rotate").hidden = links.length <= 4;
    if (!links.length) panel.append(make("p", "No more shared credits, genres or years here. Try another pick."));
  }

  function visit(item, reason = "", back = false) {
    if (!back) trail.push({ item, reason });
    selection?.abort();
    selection = new AbortController();
    const { signal } = selection;
    const id = encodeURIComponent(item.id);
    el("explorer").hidden = false;
    el("name").textContent = item.name;
    el("context").textContent = reason || el("heading").textContent;
    el("facts").textContent = join([item.releaseInfo, item.runtime, genres(item), item.certification, item.imdbRating && "★ " + item.imdbRating]);
    el("description").textContent = item.description || "";
    el("back").hidden = trail.length < 2;
    el("next").hidden = rows.length < 2;
    el("feature").dataset.tone = String(Number(item.id.slice(-3)) % 3);
    const img = el("backdrop");
    img.hidden = true;
    img.removeAttribute("src");
    if (item.background) {
      img.onload = () => { if (!signal.aborted) img.hidden = false };
      img.onerror = () => { img.hidden = true };
      img.src = item.background;
    }
    for (const row of el("results").children) row.setAttribute("aria-current", String(row.value === item.id));
    el("paths").replaceChildren(make("p", "Finding connections…"));
    el("rotate").hidden = true;
    const visited = new Set(trail.map(step => step.item.id));
    json("catalog/" + type + "/connections/seed=" + id + ".json", signal).then(page => {
      if (signal.aborted) return;
      links = items(page).filter(m => !visited.has(m.id)).map(m => ({ item: m, reason: reasonText(page.reasons?.[m.id]) }));
      linkPage = 0;
      showLinks();
    }).catch(() => {
      if (!signal.aborted) el("paths").replaceChildren(button("Retry connections", () => visit(item, reason, true)));
    });
    if (trail.length > 1 || back) {
      el("name").focus({ preventScroll: true });
      el("feature").scrollIntoView({ block: "nearest" });
    }
  }

  const result = (item, index) => {
    const b = button("", () => visit(item), "result");
    b.value = item.id;
    b.append(make("span", String(index + 1).padStart(2, "0")), make("strong", item.name),
      make("span", year(item)), make("span", genres(item)));
    return b;
  };

  async function load(append = false) {
    clearTimeout(timer);
    listing?.abort();
    listing = new AbortController();
    const { signal } = listing;
    const query = el("query").value.trim();
    const genre = el("genre").value;
    selected("shelves", query ? "" : shelf.id);
    if (!append) {
      selection?.abort();
      rows = [];
      trail = [];
      el("results").replaceChildren();
      el("explorer").hidden = el("library").hidden = true;
      status("Loading titles…");
    } else status("");
    el("load").disabled = true;
    const extra = ["skip=" + rows.length];
    if (query) extra.push("search=" + encodeURIComponent(query));
    if (genre) extra.push("genre=" + encodeURIComponent(genre));
    try {
      const path = "catalog/" + type + "/" + (query ? "search" : shelf.id) + "/" + extra.join("&") + ".json";
      const metas = items(await json(path, signal));
      if (signal.aborted) return;
      const seen = new Set(rows.map(m => m.id));
      for (const item of metas) {
        if (seen.has(item.id)) continue;
        seen.add(item.id);
        el("results").append(result(item, rows.length));
        rows.push(item);
      }
      el("load").hidden = metas.length < 20 || rows.length > 1000;
      el("load").disabled = false;
      if (!rows.length) {
        status("No matches. Try another title or genre.");
        return;
      }
      status("");
      el("library").hidden = false;
      el("heading").textContent = join([query ? "Results for “" + query + "”" : shelf.name, genre, formatName(type)]);
      if (!append) visit(rows[0]);
    } catch {
      if (!signal.aborted) status("Couldn’t load titles.", () => load(append));
    }
  }

  async function details() {
    const item = current();
    const { signal } = selection;
    const info = el("info");
    el("detail-title").textContent = item.name;
    info.replaceChildren("Loading details…");
    if (!el("details").open) el("details").showModal();
    try {
      const { meta } = await json("meta/" + type + "/" + encodeURIComponent(item.id) + ".json", signal);
      if (signal.aborted) return;
      const facts = join([meta.releaseInfo, meta.runtime, meta.certification, meta.imdbRating && "★ " + meta.imdbRating]);
      info.replaceChildren(make("p", facts), make("p", meta.description));
      for (const [label, items] of [["Genres", meta.genres], ["Director or creator", meta.director],
        ["Starring", meta.cast], ["Countries", meta.details?.countries], ["Studios and networks", meta.details?.studios]]) {
        if (!items?.length) continue;
        const line = make("p");
        line.append(make("span", label), items.join(", "));
        info.append(line);
      }
      if (meta.videos?.length) {
        const episodes = make("details");
        episodes.append(make("summary", "Episodes (" + meta.videos.length + ")"));
        for (const v of meta.videos) episodes.append(make("p", "S" + v.season + " E" + v.episode + " · " + v.title));
        info.append(episodes);
      }
    } catch {
      if (!signal.aborted) info.replaceChildren(button("Retry details", details));
    }
  }

  el("more").onclick = details;
  el("rotate").onclick = () => { linkPage = linkPage + 4 < links.length ? linkPage + 4 : 0; showLinks() };
  el("back").onclick = () => {
    if (trail.length < 2) return;
    trail.pop();
    visit(current(), trail.at(-1).reason, true);
  };
  el("next").onclick = () => {
    const visited = new Set(trail.map(step => step.item.id));
    const fresh = rows.find(m => !visited.has(m.id));
    const index = rows.findIndex(m => m.id === current().id);
    visit(fresh ?? rows[(index + 1) % rows.length]);
  };
  el("load").onclick = () => load(true);
  el("genre").onchange = () => load();
  el("search").onsubmit = e => { e.preventDefault(); if (shelf) load() };
  el("query").oninput = () => {
    clearTimeout(timer);
    if (shelf) timer = setTimeout(() => load(), 250);
  };

  async function start() {
    try {
      manifest = await json("manifest.json");
      el("types").replaceChildren(...manifest.types.map(ty => {
        const b = button(formatName(ty), () => setType(ty));
        b.value = ty;
        return b;
      }));
      el("filters").hidden = false;
      await setType(manifest.types[0]);
    } catch {
      status("Couldn’t open this catalog.", start);
    }
  }
  await start();
}

if (typeof document !== "undefined" && document.getElementById("explorer")) mount(document);
