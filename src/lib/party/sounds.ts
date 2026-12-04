let ctx: AudioContext | null = null;
const NOTES = [659.25, 987.77], [GAP, RING, LEVEL] = [0.11, 0.5, 0.12];

export function partyChime(kind: "join" | "leave") {
  const ac = (ctx ??= new AudioContext());
  if (ac.state === "suspended") void ac.resume();
  const t0 = ac.currentTime + 0.02;
  (kind === "join" ? NOTES : [...NOTES].reverse()).forEach((f, i) => {
    const at = t0 + i * GAP, gain = ac.createGain();
    gain.gain.setValueAtTime(0, at);
    gain.gain.linearRampToValueAtTime(LEVEL, at + 0.008);
    gain.gain.exponentialRampToValueAtTime(0.0001, at + RING);
    gain.connect(ac.destination);
    for (const [mult, amp] of [[1, 1], [2, 0.18]]) {
      const osc = ac.createOscillator(), g = ac.createGain();
      osc.frequency.value = f * mult;
      g.gain.value = amp;
      osc.connect(g).connect(gain);
      osc.start(at);
      osc.stop(at + RING + 0.05);
    }
  });
}
