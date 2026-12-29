import { expect, test } from "bun:test";
import { Window } from "happy-dom";
import { mount } from "../crates/index/src/bin/server/explore.js";

const movie = { type: "movie", id: "tt11", name: "Wind & Willow", releaseInfo: "1999" };
const other = { type: "movie", id: "tt12", name: "Paper Tides", releaseInfo: "1987" };
const linked = { type: "movie", id: "tt13", name: "A Field Guide", releaseInfo: "2008" };
const series = { type: "series", id: "tt14", name: "North Window", releaseInfo: "2025" };
const manifest = {
  types: ["movie", "series"],
  catalogs: ["movie", "series"].flatMap(type => [
    { type, id: "trending", name: "Trending", extra: [{ name: "genre", options: ["Drama"] }] },
    { type, id: "short", name: "Short" },
    { type, id: "connections", name: "Connections", extra: [{ name: "seed", isRequired: true }] },
  ]),
};

test("the hosted explorer can branch outside a list, return, filter and change format without stale results", async () => {
  const window = new Window({ settings: { disableJavaScriptFileLoading: true, disableCSSFileLoading: true } });
  try {
    const doc = window.document;
    doc.write(await Bun.file("crates/index/src/bin/server/explore.html").text());
    const get = (id: string) => doc.getElementById(id)!;
    const calls: string[] = [];
    let release!: () => void;
    const pending = new Promise<void>(resolve => { release = resolve });
    const request = async (path: string) => {
      calls.push(path);
      let result: unknown;
      if (path === "./manifest.json") result = manifest;
      else if (path.includes("/connections/")) result = {
        metas: [linked], reasons: { [linked.id]: { kind: "cast", value: "Eli Moss" } },
      };
      else if (path.includes("/meta/")) result = { meta: { ...movie, runtime: "80 min", description: "<b>Literal</b>" } };
      else if (path.includes("/series/")) result = { metas: [series] };
      else if (path.includes("/short/")) { await pending; result = { metas: [other] } }
      else if (path.includes("/search/")) result = { metas: [] };
      else result = { metas: [movie, other], runtimes: { [movie.id]: "80 min" } };
      return { ok: true, json: () => result };
    };
    await mount(doc, request);
    const settle = () => Bun.sleep(0);
    await settle();
    expect(get("shelves").children.length).toBe(2);
    expect(get("name").textContent).toBe(movie.name);
    expect(get("facts").textContent).toContain("80 min");
    expect(get("paths").textContent).toContain("Eli Moss");
    get("paths").querySelector("button")!.click();
    await settle();
    expect(get("name").textContent).toBe(linked.name);
    expect(get("paths").querySelector("button")).toBeNull();
    get("back").click();
    expect(get("name").textContent).toBe(movie.name);
    get("more").click();
    await settle();
    expect(get("info").textContent).toContain("80 min");
    expect(get("info").textContent).toContain("<b>Literal</b>");
    expect(get("info").querySelector("b")).toBeNull();
    doc.querySelector("dialog")!.close();
    get("next").click();
    expect(get("name").textContent).toBe(other.name);
    doc.querySelector("select")!.value = "Drama";
    get("genre").dispatchEvent(new window.Event("change"));
    await settle();
    expect(calls.some(p => p.endsWith("&genre=Drama.json"))).toBe(true);
    doc.querySelector("input")!.value = "Wind & Willow";
    get("search").dispatchEvent(new window.Event("submit", { cancelable: true }));
    await settle();
    expect(calls.at(-1)).toContain("search=Wind%20%26%20Willow");
    expect(get("explorer").hidden).toBe(true);
    expect(get("status").textContent).toContain("No matches");
    get("shelves").querySelectorAll("button")[1].click();
    get("types").querySelectorAll("button")[1].click();
    await settle();
    release();
    await settle();
    expect(get("name").textContent).toBe(series.name);
  } finally {
    await window.happyDOM.close();
  }
});
