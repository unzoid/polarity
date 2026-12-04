import "./storageStub";
import { describe, expect, test } from "bun:test";
import type { MpvTrack } from "../src/components/player/mpvMedia";
import { mpvSelection } from "../src/components/player/trackChoice";

const file = (sel: { audio?: number; sub?: number; secondary?: number } = {}): MpvTrack[] => [
  { id: 1, type: "video", codec: "hevc", selected: true },
  { id: 1, type: "audio", lang: "jpn", selected: sel.audio === 1 },
  { id: 2, type: "audio", lang: "eng", selected: sel.audio === 2 },
  { id: 1, type: "sub", lang: "eng", title: "Full", selected: sel.sub === 1 || sel.secondary === 1, "main-selection": sel.secondary === 1 ? 1 : sel.sub === 1 ? 0 : undefined },
  { id: 2, type: "sub", lang: "eng", title: "Signs", selected: sel.sub === 2 || sel.secondary === 2, "main-selection": sel.secondary === 2 ? 1 : sel.sub === 2 ? 0 : undefined },
];
const ADDON = [{ key: "ext:abc", lang: "fr", url: "https://subs.example.com/episode.fr.srt" }];

describe("mpvSelection", () => {
  test("reads embedded, explicit, off, secondary, add-on, and local subtitle selections", () => {
    expect(mpvSelection(file({ audio: 1, sub: 1 }), "auto", "auto", ADDON)).toMatchObject({ audioId: "1", subId: "emb:1" });
    expect(mpvSelection(file({ audio: 1, sub: 1 }), 2, 2, ADDON)).toMatchObject({ audioId: "1", subId: "emb:1" });
    expect(mpvSelection(file().map(({ selected: _, ...t }) => t), 2, 2, ADDON)).toMatchObject({ audioId: "2", subId: "emb:2" });
    expect([
      mpvSelection(file({ audio: 2 }), "auto", "auto", ADDON).subId,
      mpvSelection(file({ audio: 2 }), "auto", "no", ADDON).subId,
      mpvSelection(file({ audio: 2, sub: 2 }), "auto", "no", ADDON).subId,
      mpvSelection(file({ audio: 1, secondary: 1 }), "auto", "auto", ADDON).subId,
      mpvSelection(file({ audio: 1, sub: 2, secondary: 1 }), "auto", "auto", ADDON).subId,
    ]).toEqual(["off", "off", "emb:2", "off", "emb:2"]);

    const ext = (url: string, extra: Partial<MpvTrack> = {}): MpvTrack[] => [...file({ audio: 1, ...(extra["main-selection"] ? { sub: 1 } : {}) }), { id: 3, type: "sub", lang: "fra", external: true, "external-filename": url, selected: true, ...extra }];
    expect(mpvSelection(ext(ADDON[0].url), "auto", "auto", ADDON).subId).toBe("ext:abc");
    expect(mpvSelection(ext("https://other.example.org/x.srt"), "auto", "auto", ADDON).subId).toBe("ext:abc");
    expect(mpvSelection(ext("https://other.example.org/x.srt"), "auto", "auto", []).subId).toBeUndefined();
    expect(mpvSelection([{ id: 1, type: "video", selected: true }], "auto", "auto", []).audioId).toBeUndefined();

    expect(mpvSelection(file({ audio: 1, sub: 2, secondary: 1 }), "auto", "auto", ADDON).secondId).toBe("emb:1");
    expect(mpvSelection(file({ audio: 1, sub: 2 }), "auto", "auto", ADDON).secondId).toBe("off");
    expect(mpvSelection(ext(ADDON[0].url, { "main-selection": 1 }), "auto", "auto", ADDON)).toMatchObject({ subId: "emb:1", secondId: "ext:abc" });
    expect(mpvSelection([...file({ audio: 1 }), { id: 3, type: "sub", lang: "eng", external: true, "external-filename": "C:\\Videos\\Film.en.srt", selected: true }], "auto", "auto", ADDON).subId).toBe("emb:3");
  });
});
