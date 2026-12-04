const ENTRANCES: readonly (readonly [string, number])[] = [["rise", 4], ["icon-swap", 2]];
const STEP = 0.125;

function faintPicture(): string | null {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 16;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  ctx.fillStyle = "rgb(128 128 128 / 0.004)";
  ctx.fillRect(0, 0, 16, 16);
  return canvas.toDataURL("image/png");
}

export function warmUpBlurShaders() {
  const box = document.createElement("div");
  box.className = "shader-warmup";
  box.setAttribute("aria-hidden", "true");
  const picture = faintPicture();
  const frozen = (el: HTMLElement, name: string, from: number, blur: number) => {
    el.style.animationName = name;
    el.style.animationDelay = `${-(1 - blur / from)}s`;
    box.append(el);
  };
  const pictures: HTMLImageElement[] = [];
  const img = (className?: string) => {
    const el = document.createElement("img");
    el.alt = "";
    if (className) el.className = className;
    el.src = picture!;
    pictures.push(el);
    return el;
  };
  for (const [name, from] of ENTRANCES) {
    for (let blur = STEP; blur < from; blur += STEP) {
      const text = document.createElement("span");
      text.textContent = "Aa";
      frozen(text, name, from, blur);
      if (picture) frozen(img(), name, from, blur);
    }
  }
  if (picture) box.append(img("detail-bg-blur"));
  void Promise.all(pictures.map((p) => p.decode().catch(() => {}))).then(() => {
    document.body.append(box);
    requestAnimationFrame(() => requestAnimationFrame(() => box.remove()));
  });
}
