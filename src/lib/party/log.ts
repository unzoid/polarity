export interface PartyLogLine { at: number; text: string; }

const MAX_LINES = 600;
export const tag = (id: string | null | undefined) => (id ? id.slice(0, 8) : "nobody");

export function createPartyLog(max = MAX_LINES) {
  let lines: PartyLogLine[] = [], start: { wall: number; at: number } | null = null, dropped = 0;
  return {
    reset(wall: number, at: number) { lines = []; dropped = 0; start = { wall, at }; },
    add(at: number, text: string) {
      if (!start) return;
      lines.push({ at, text });
      if (lines.length > max) { lines = lines.slice(-max); dropped++; }
    },
    lines: () => lines,
    text(summary: string[] = []) {
      if (!start) return "No watch party yet on this device.";
      const s = start;
      return [
        "Polarity watch party log",
        `Started ${new Date(s.wall).toISOString()}; times below are seconds since then, by this device's clock.`,
        ...summary,
        ...(dropped ? ["(older lines dropped)"] : []),
        "",
        ...lines.map((l) => `+${((l.at - s.at) / 1000).toFixed(3).padStart(9)}  ${l.text}`),
      ].join("\n");
    },
  };
}

export type PartyLog = ReturnType<typeof createPartyLog>;
