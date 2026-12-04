import { anilistLimiter, limitedFetch, PRIORITY } from "../net/limiter";
import { isRecord, listOf, num, str } from "../parse";
import { bearerHeader, dedupById, paginate } from "../syncCore/http";
import { isStatus, ListError, SignedOut, type Caller, type EntryChange, type ListEntry, type Viewer } from "./entry";

const ENTRY_FIELDS = "id mediaId status progress score repeat updatedAt";

async function ask(query: string, variables: Record<string, unknown>, { token, fetch: doFetch, priority, signal }: Caller) {
  const res = await limitedFetch(
    anilistLimiter, "https://graphql.anilist.co",
    { method: "POST", headers: { "Content-Type": "application/json", Accept: "application/json", ...bearerHeader(token) }, body: JSON.stringify({ query, variables }), signal },
    { priority: priority ?? PRIORITY.visible, fetch: doFetch },
  );
  if (res.status === 401) throw new SignedOut();
  const json: unknown = await res.json().catch(() => null);
  const errors = isRecord(json) && Array.isArray(json.errors) ? json.errors : [];
  if (errors.some((e) => isRecord(e) && (e.status === 401 || /invalid token/i.test(str(e.message) ?? "")))) throw new SignedOut();
  const data = isRecord(json) && isRecord(json.data) ? json.data : undefined;
  if (!res.ok || !data) throw new ListError((isRecord(errors[0]) ? str(errors[0].message) : undefined) ?? `AniList answered ${res.status}`, res.status);
  return data;
}

export function readEntry(v: unknown): ListEntry | undefined {
  if (!isRecord(v)) return undefined;
  const [id, mediaId] = [num(v.id), num(v.mediaId)];
  if (id === undefined || mediaId === undefined || !isStatus(v.status)) return undefined;
  const entry: ListEntry = { id, mediaId, status: v.status, progress: num(v.progress) ?? 0, score: num(v.score) ?? 0, repeat: num(v.repeat) ?? 0, updatedAt: num(v.updatedAt) ?? 0 };
  if (isRecord(v.media)) {
    const m = v.media, title = isRecord(m.title) ? m.title : {}, cover = isRecord(m.coverImage) ? m.coverImage : {};
    Object.assign(entry, { episodes: num(m.episodes) ?? null, isAdult: m.isAdult === true, format: str(m.format), title: str(title.english) || str(title.romaji) || str(title.native) || undefined, poster: str(cover.extraLarge) || str(cover.large) || undefined });
  }
  const created = num(v.createdAt);
  return created ? { ...entry, createdAt: created } : entry;
}

export async function viewer(caller: Caller): Promise<Viewer> {
  const data = await ask("query { Viewer { id name mediaListOptions { scoreFormat } options { displayAdultContent } } }", {}, caller);
  const v = isRecord(data.Viewer) ? data.Viewer : undefined, id = num(v?.id);
  if (!v || id === undefined) throw new Error("AniList didn't say who is signed in");
  return { id, name: str(v.name) ?? "", scoreFormat: (isRecord(v.mediaListOptions) && str(v.mediaListOptions.scoreFormat)) || "POINT_10", adult: isRecord(v.options) && v.options.displayAdultContent === true };
}

export async function entryFor(userId: number, mediaId: number, caller: Caller): Promise<ListEntry | null> {
  const data = await ask(`query ($u: Int, $m: Int) { Page(perPage: 1) { mediaList(userId: $u, mediaId: $m) { ${ENTRY_FIELDS} } } }`, { u: userId, m: mediaId }, caller);
  return listOf(isRecord(data.Page) ? data.Page.mediaList : [], readEntry)[0] ?? null;
}

export async function saveEntry(mediaId: number, change: EntryChange, caller: Caller): Promise<ListEntry> {
  const data = await ask(`mutation ($m: Int, $s: MediaListStatus, $p: Int, $sc: Float, $r: Int) { SaveMediaListEntry(mediaId: $m, status: $s, progress: $p, score: $sc, repeat: $r) { ${ENTRY_FIELDS} } }`, { m: mediaId, s: change.status, p: change.progress, sc: change.score, r: change.repeat }, caller);
  const saved = readEntry(data.SaveMediaListEntry);
  if (!saved) throw new Error("AniList didn't return the saved entry");
  return saved;
}

export const deleteEntry = async (entryId: number, caller: Caller): Promise<void> => void (await ask("mutation ($id: Int) { DeleteMediaListEntry(id: $id) { deleted } }", { id: entryId }, caller));

export const wholeList = async (userId: number, caller: Caller): Promise<ListEntry[]> =>
  dedupById(await paginate(40, async (chunk) => {
    const data = await ask(
      `query ($u: Int, $c: Int) { MediaListCollection(userId: $u, type: ANIME, chunk: $c, perChunk: 500) { hasNextChunk lists { entries { ${ENTRY_FIELDS} createdAt media { episodes isAdult format title { english romaji native } coverImage { extraLarge large } } } } } }`,
      { u: userId, c: chunk }, { ...caller, priority: caller.priority ?? PRIORITY.near },
    );
    const col = isRecord(data.MediaListCollection) ? data.MediaListCollection : {};
    return { items: (Array.isArray(col.lists) ? col.lists : []).flatMap((l) => (isRecord(l) ? listOf(l.entries, readEntry) : [])), more: col.hasNextChunk === true };
  }));

export async function changedSince(userId: number, since: number, caller: Caller): Promise<ListEntry[]> {
  const data = await ask(`query ($u: Int) { Page(perPage: 50) { mediaList(userId: $u, type: ANIME, sort: UPDATED_TIME_DESC) { ${ENTRY_FIELDS} } } }`, { u: userId }, { ...caller, priority: caller.priority ?? PRIORITY.background });
  return listOf(isRecord(data.Page) ? data.Page.mediaList : [], readEntry).filter((e) => e.updatedAt > since);
}
