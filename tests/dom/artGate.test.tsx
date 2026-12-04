import { expect, test } from "bun:test";
import { act } from "react";
import { ArtTitle, Card } from "../../src/components/title/Card";
import { TitleHeading } from "../../src/components/title/TitleHeading";
import { markImageLoaded, useArtGate } from "../../src/lib/ui";
import { render } from "./render";

const fire = (el: Element | null, type: "load" | "error") => act(async () => void el!.dispatchEvent(new Event(type)));
const landscape = (art: string, logo?: string, artFallbacks?: string[]) => (
  <Card shape="landscape" art={art} artFallbacks={artFallbacks} title="A Placeholder Film">
    <ArtTitle name="A Placeholder Film" logo={logo} />
  </Card>
);

test("card logo waits for art (or fallback/failure), skips fade when cached, and renders ready with no art", async () => {
  const a = await render(landscape("https://media.example.com/gate-1.jpg", "https://media.example.com/gate-1-logo.png"));
  const frameA = a.container.querySelector(".card-frame")!;
  const logoA = a.container.querySelector(".card-logo")!;
  expect([frameA.getAttribute("data-art"), logoA.classList.contains("art-after"), a.container.querySelector(".card-art-scrim")!.classList.contains("art-after")]).toEqual(["pending", true, true]);
  await fire(logoA, "load");
  expect(frameA.getAttribute("data-art")).toBe("pending");
  await fire(a.container.querySelector(".card-img"), "load");
  expect(frameA.getAttribute("data-art")).toBe("ready");
  await a.unmount();

  const b = await render(landscape("https://media.example.com/gate-2.jpg", "https://media.example.com/gate-2-logo.png"));
  expect(b.container.querySelector(".card-frame")!.getAttribute("data-art")).toBe("pending");
  await fire(b.container.querySelector(".card-img"), "error");
  expect(b.container.querySelector(".card-frame")!.getAttribute("data-art")).toBe("ready");
  expect(b.container.querySelector(".card-logo")).not.toBeNull();
  await b.unmount();

  const c = await render(landscape("https://media.example.com/gate-3.jpg", undefined, ["https://media.example.com/gate-3b.jpg"]));
  await fire(c.container.querySelector(".card-img"), "error");
  expect(c.container.querySelector(".card-frame")!.getAttribute("data-art")).toBe("pending");
  expect(c.container.querySelector(".card-img")!.getAttribute("src")).toBe("https://media.example.com/gate-3b.jpg");
  await fire(c.container.querySelector(".card-img"), "load");
  expect(c.container.querySelector(".card-frame")!.getAttribute("data-art")).toBe("ready");
  await c.unmount();

  markImageLoaded("https://media.example.com/gate-4.jpg");
  markImageLoaded("https://media.example.com/gate-4-logo.png");
  const d = await render(landscape("https://media.example.com/gate-4.jpg", "https://media.example.com/gate-4-logo.png"));
  expect([d.container.querySelector(".card-frame")!.getAttribute("data-art"), d.container.querySelector(".card-img")!.getAttribute("data-loaded"), d.container.querySelector(".card-logo")!.getAttribute("data-loaded")]).toEqual(["ready", "true", "true"]);
  await d.unmount();

  const e = await render(<Card shape="landscape" title="A Placeholder Film" fallback={<span>A Placeholder Film</span>}><ArtTitle name="A Placeholder Film" /></Card>);
  expect(e.container.querySelector(".card-frame")!.getAttribute("data-art")).toBe("ready");
});

test("a hero's name waits for its backdrop, which another image on the page loads", async () => {
  const Hero = ({ background }: { background?: string }) => (
    <section className="detail-hero" {...useArtGate(background)}><TitleHeading name="A Placeholder Film" look="detail" /></section>
  );
  const { container } = await render(<Hero background="https://media.example.com/gate-5.jpg" />);
  const hero = container.querySelector(".detail-hero")!;
  expect(hero.getAttribute("data-art")).toBe("pending");
  expect(container.querySelector("h1")!.classList.contains("art-after")).toBe(true);
  await act(async () => markImageLoaded("https://media.example.com/gate-5.jpg"));
  expect(hero.getAttribute("data-art")).toBe("ready");
});
