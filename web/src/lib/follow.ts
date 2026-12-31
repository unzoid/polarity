import { onCleanup } from "solid-js";

/**
 * Follows the scrolling through `section`, whose first child stays in view meanwhile. `tell` hears how far it is, from 0
 * (the child comes to rest) to 1 (it leaves). Nothing listens while the section is out of view.
 */
export function follow(section: HTMLElement, tell: (at: number) => void) {
  const look = () => {
    const { top, height } = section.getBoundingClientRect();
    tell(Math.min(1, Math.max(0, -top / (height - section.firstElementChild!.clientHeight))));
  };
  const near = new IntersectionObserver(([entry]) => {
    if (entry.isIntersecting) addEventListener("scroll", look, { passive: true });
    else removeEventListener("scroll", look);
    look();
  });
  near.observe(section);
  onCleanup(() => {
    near.disconnect();
    removeEventListener("scroll", look);
  });
}

/** Scrolls to a place in such a section. */
export function goTo(section: HTMLElement, at: number) {
  const room = section.offsetHeight - section.firstElementChild!.clientHeight;
  const isStill = matchMedia("(prefers-reduced-motion: reduce)").matches;
  scrollTo({ top: scrollY + section.getBoundingClientRect().top + at * room, behavior: isStill ? "auto" : "smooth" });
}
