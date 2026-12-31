import type { JSX } from "solid-js";

/** The name of a part of the page, and what it does. */
export function Heading(props: { title: string; children?: JSX.Element; isCentred?: boolean }) {
  return (
    <header class={props.isCentred ? "text-center" : ""}>
      <h2 class="text-headline">{props.title}</h2>
      <p class={`text-lede mt-5 max-w-[42rem] ${props.isCentred ? "mx-auto" : ""}`}>{props.children}</p>
    </header>
  );
}
