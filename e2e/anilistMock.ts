import type { Page } from "@playwright/test";
import { png } from "./media";

export const FRANCHISES = 30;
export const LONG = 5;
const BASE = 880_000;
const len = (f: number) => (f === LONG ? 8 : 3);
export const entryId = (franchise: number, k: number) => BASE + franchise * 10 + k;
const known = (id: number) => id >= BASE && id < BASE + FRANCHISES * 10 && (id - BASE) % 10 < len(Math.floor((id - BASE) / 10));

const card = (id: number) => {
  const f = Math.floor((id - BASE) / 10), k = (id - BASE) % 10;
  return {
    id, idMal: null, type: "ANIME", format: "TV", status: "FINISHED", episodes: 12, duration: 24,
    season: "SPRING", seasonYear: 2001 + k, averageScore: 70, popularity: 10_000 - f, genres: ["Adventure"],
    title: { romaji: `Kazeori ${f} ${k}`, english: k ? `Windfold ${f}: Part ${k + 1}` : `Windfold ${f}`, native: null },
    coverImage: { extraLarge: `https://art.example/cover/${id}.png`, large: `https://art.example/cover/${id}.png`, color: "#4a6fa5" },
    bannerImage: `https://art.example/banner/${id}.png`, startDate: { year: 2001 + k, month: 4, day: 1 },
    nextAiringEpisode: null, description: `Invented entry ${k + 1} of franchise ${f}.`,
  };
};

function media(id: number, depth = 1): Record<string, unknown> {
  const k = (id - BASE) % 10, last = len(Math.floor((id - BASE) / 10)) - 1;
  const node = (n: number) => (depth > 0 ? media(n, depth - 1) : { ...card(n), relations: { edges: [] } });
  return {
    ...card(id),
    relations: { edges: [...(k > 0 ? [{ relationType: "PREQUEL", node: node(id - 1) }] : []), ...(k < last ? [{ relationType: "SEQUEL", node: node(id + 1) }] : [])] },
    synonyms: [], source: "ORIGINAL", hashtag: null, meanScore: 70, favourites: 0, isAdult: false,
    countryOfOrigin: "JP", endDate: { year: 2001, month: 6, day: 30 }, trailer: null,
    studios: { edges: [] }, tags: [], characters: { edges: [] }, staff: { edges: [] },
    recommendations: { pageInfo: { hasNextPage: false }, nodes: [] }, externalLinks: [], rankings: [], airingSchedule: { nodes: [] },
  };
}

function topFields(query: string) {
  const out: { key: string; name: string; args: string }[] = [];
  for (let i = query.indexOf("{") + 1, depth = 0; i < query.length; i++) {
    const c = query[i];
    if (c === "{") depth++;
    else if (c === "}") { if (depth === 0) break; depth--; }
    else if (depth === 0) {
      const m = /^\s*(?:(\w+)\s*:\s*)?(\w+)\s*(\(([^)]*)\))?\s*\{/.exec(query.slice(i));
      if (m) { out.push({ key: m[1] ?? m[2], name: m[2], args: m[4] ?? "" }); i += m[0].length - 2; }
    }
  }
  return out;
}

const arg = (args: string, name: string, vars: Record<string, unknown>) => {
  const m = new RegExp(`\\b${name}\\s*:\\s*(\\$\\w+|[\\w"]+|\\[[^\\]]*\\])`).exec(args);
  if (!m) return undefined;
  const v = m[1];
  return v.startsWith("$") ? vars[v.slice(1)] : v.startsWith("[") ? JSON.parse(v) : /^\d+$/.test(v) ? Number(v) : v.replace(/"/g, "");
};

export function mediaAnswer(body: string | null, find: (id: number) => unknown): Record<string, unknown> | undefined {
  const { query = "", variables = {} } = JSON.parse(body || "{}") as { query?: string; variables?: Record<string, unknown> };
  const fields = topFields(query).filter((f) => f.name === "Media");
  return fields.length ? Object.fromEntries(fields.map((f) => [f.key, find(Number(arg(f.args, "id", variables))) ?? null])) : undefined;
}

export async function serveAnimeMock(app: Page, findMedia: (id: number) => unknown, findZip: (id: number) => unknown) {
  await app.route("https://graphql.anilist.co/**", async (route) => {
    const data = mediaAnswer(route.request().postData(), findMedia);
    await route.fulfill({ json: { data: data ?? { Page: { media: [], pageInfo: { hasNextPage: false } } } } });
  });
  await app.route("https://api.ani.zip/**", (route) => {
    const zip = findZip(Number(new URL(route.request().url()).searchParams.get("anilist_id")));
    return zip ? route.fulfill({ json: zip }) : route.fulfill({ status: 404, json: {} });
  });
}

const firsts = () => Array.from({ length: FRANCHISES }, (_, f) => media(entryId(f, 0), 0));

export function answerAniList(query: string, vars: Record<string, unknown>) {
  const data: Record<string, unknown> = {};
  for (const f of topFields(query)) {
    if (f.name === "Media") { const id = Number(arg(f.args, "id", vars)); data[f.key] = known(id) ? media(id) : null; }
    else if (f.name === "Page") {
      const ids = arg(f.args, "id_in", vars);
      const list = Array.isArray(ids) ? ids.filter((n) => known(Number(n))).map((n) => media(Number(n))) : firsts().slice(0, Number(arg(f.args, "perPage", vars) ?? 24));
      data[f.key] = { pageInfo: { hasNextPage: false }, media: list };
    } else data[f.key] = null;
  }
  return data;
}

export async function serveAniList(app: Page) {
  let n = 0;
  await app.route("https://graphql.anilist.co/**", async (route) => {
    n++;
    if (process.env.ANILIST_LOG) {
      const body = route.request().postData() ?? "";
      const asked = [...body.matchAll(/m(\d+): Media/g)].map((m) => m[1]);
      console.log("Q", n, asked.length ? `${body.includes("airingSchedule") ? "page" : "link"} ${asked.join(" ")}` : body.replace(/\\n|\s+/g, " ").slice(0, 100));
    }
    const { query, variables } = JSON.parse(route.request().postData() ?? "{}") as { query: string; variables?: Record<string, unknown> };
    const data = answerAniList(query, variables ?? {});
    const headers = { "access-control-allow-origin": "*" };
    const fields = topFields(query).filter((f) => f.name === "Media");
    if (fields.some((f) => data[f.key] === null)) {
      for (const f of fields) data[f.key] = null;
      return route.fulfill({ status: 404, json: { errors: [{ message: "Not Found.", status: 404 }], data }, headers });
    }
    await route.fulfill({ json: { data }, headers });
  });
  await app.route("https://art.example/**", (route) =>
    route.fulfill({ body: png(32, 18, (x) => [40 + x * 4, 80, 140, 255]), contentType: "image/png", headers: { "access-control-allow-origin": "*" } }),
  );
  return { count: () => n, reset: () => void (n = 0) };
}
