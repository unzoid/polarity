# Motion

How things move in Polarity, and where that comes from.

The model is Family, the wallet by Benji Taylor and his team. All 62 recordings of it were watched, and the
ones that say the most were measured frame by frame (60 frames a second). "Measured" below means a curve was
fitted to the frames. "Seen" means it was read off single frames, so times are good to about 20 ms. None of the
articles gives a number of the app itself.

## What Family does

Three ideas, in the order in which they matter ([Family Values](https://benji.org/family-values)).

1. **Simplicity.** One thing at a time. A flow is a row of small cards ("trays"), each with one title, one
   content and one main button. The page stays visible behind them, so nobody is taken away from it.
2. **Fluidity.** Nothing teleports. What is in both states is the same object and moves. What is new comes from
   where it belongs. A word that stays keeps its letters in place while the others change.
3. **Delight.** The rarer something is, the more it may do. A backup that is made once gets confetti. A number
   that is typed all day gets a digit that rises 10 pixels.

What follows from them, and is easy to get wrong:

- An object must never be there twice. If a card grows out of a button, the button is gone until it is back.
- Direction means something. A tab to the right comes from the right. Back goes the other way.
- What did not change does not move. The title, the close button and the card stay while the content changes.
- Things that belong together start together. There is no staircase of delays, except for a small success.
- A press answers at once, also when the result takes longer.

## What was measured

| What | Spring (response, damping) | How sure |
|---|---|---|
| A tray opens | 0.22 s, 0.88 (stiffness 800, damping 50, mass 1), 0.6 % over | measured in 3 recordings, off by 0.13 % at most |
| A tray becomes higher or lower | 0.23 to 0.26 s, 0.9 to 1.0 | measured in 2 |
| Cards change places, a card becomes a page | 0.37 s, 0.94 | measured in 2 |
| A button becomes narrower for a second one | the one of the tray | measured in 1 |

| What | Time | How sure |
|---|---|---|
| Old content fades away | 140 ms | seen |
| New content fades in, from 95 % of its size | 150 to 170 ms, begins together with the old | seen |
| A button is pressed | to 95 % in 100 ms, springs back | seen |
| A button turns into a spinner | 170 ms | seen |
| A button becomes usable (its color) | 130 to 150 ms | seen |
| A label changes: letters that go, that come | 130 ms, 100 ms | seen |
| Another page comes in | 200 to 250 ms, from 30 % of the width, fades in the first 150 to 230 | seen |
| A check mark | 100 ms, grows from the middle of its ring | seen |
| A message at the top | 200 ms, grows from the middle | seen |

## Where Family uses what

| In Family | Recordings | In Polarity |
|---|---|---|
| Tray out of a button, and back into it | 1365, 1369, 1380 | `present_tray`, two-step sign-in and passkeys |
| Tray changes its height, content fades | 1367, 1375 | `flow` on a tray |
| "Continue" becomes "Continue with Adjustments", "Add" becomes "Add 2 Wallets" | 1375, 1379, 1392 | `morph`, titles of `GlassButton` |
| Digits rise and roll, commas slide | 1376, 1377, 1390 | `morph` for counts and times |
| Button shrinks into a spinner, or fades with one in it | 0549, 1368, 1391 | `set_busy` with `design::glass` |
| Cards sort themselves, rows make room | 1382, 1386, 1392 | `flow` |
| Pages push, the title and the button stay | 1355, 1360, 1361 | `flow` with `way`, login, settings |
| The mark of the chosen tab glides | 1134, 1376 | `Mark`, `SegmentedControl`, the bar |
| Lock snaps shut, key sends rings | 0580, 0581 | `Moment` |
| Check mark draws itself | 0554, 1394 | `Moment`, `GlassButton::tell` |
| Message at the top | 1368, 1393 | the notice of the shell |
| The spinner goes on in the bar after its tray is gone | 1396 | not used, nothing here goes on that long without its own page |
| What is chosen flies into a trash can | 0780 | `bin.rs`, for all that is taken out of the library |
| Confetti, coins, mascots | 0554, 1388, 1222 | not used, they are the voice of a wallet |

## When the button of a menu goes away

A menu goes back into its button. When the page slides away with that button, `let_go` has the menu fade where it is
and the button is whole again at once. Otherwise both would be seen over the next page.

## An empty page

The drawings are in `empty.rs`. Each is one thing in lines, with three copies behind it that get fainter. They come out
of it once, when the page is seen for the first time. A new empty page takes one of them, a short title and at most one
sentence that says what will be here.

## The rules here

All of it is in `uiui`, so a page does not choose a spring or a time.

- `flow(id)` lays out like a `div`. What is new in it fades in, what is gone fades out, the rest glides, and the
  size follows. Something else in the same place gets another key.
  - A list that scrolls says with `turns_with` what makes it change, such as its order. Cards that only come
    into view are there at once.
  - Something with glass in it comes as real glass at its place, and what leaves is a picture cut out along its
    own edge. So it never begins dark and has no square around it.
  - `comes_from(x, y)` is for what is there for a while, such as the bar of what is chosen. It goes back the same
    way. With `way(x, y)` it goes on in the other direction, as pages do.
  - `dissolves(key)` is for one that the user took away. It falls to dust.
- `morph(id, words)` is one line of text whose letters stay, go and come. `ends` and `centered` are for lines
  that are not at the left of what they are in.
- `glide(id, value)` is for a single number, such as how far a bar or a row of stars is filled.
- `.fades()` on an element with an id lets its colors and its opacity follow. A hover does so by itself, and only
  with an id.
- `Mark` is what lies behind the chosen one of several, and glides to the next one.
- `GlassButton` changes its title, symbol, color and width by itself. `set_busy` turns it into the spinner,
  `tell` shows a check mark and a word for a moment.
- `present_tray` is for a short flow that begins at a button. A question with two answers stays a dialog. It
  tells the answer as it begins to go, so that the page changes with it and not after it.
- `Moment` is for what happens once: two-step sign-in, a passkey, a device that was let in.

| Name in `flow.rs` | Value | For |
|---|---|---|
| `opens()` | 0.22 s, 0.88 | what opens in place |
| `moves()` | 0.26 s, 0.90 | places and sizes |
| `travels()` | 0.37 s, 0.94 | large things and ways over 260 points |
| `GOES`, `COMES` | 0.14 s, 0.17 s | fading |

## What stays while the rest changes

- What two states have in common is never exchanged. That goes for Back and Close between the steps of a sheet, for the
  cells of a code, for the names of the days, for two dialogs in a row and for a title that is in both lists.
- A number that counts changes its digits and not the line it is in.
- Lines with next to nothing in common cross in their place, so that no letter flies through the others.
- What was found stays until it is known what comes next. A heading changes together with what it is about.
- What the user chose stays when more arrives: a group of credits, a selection, the place in a chat.
- A step that goes keeps the words it had as it began to go.

## What comes out of what

- A sheet grows out of the card, the picture or the button that asked for it and goes back there: Continue Watching,
  a download on its way, a person, a profile, the banner. The banner becomes the top of its sheet, and its title goes
  along.
- Asked for again while it goes, a sheet turns around. There is never a second one.
- New Playlist is a tray that goes into the card it made. The name of a playlist goes from its card to the top of its
  page.
- Another look of the episodes or of the ratings takes each of them to its place in it.
- The sheet of the friends becomes the card of the watch party with `turn_to_tray`. What is on the card has its place
  from the start, and the edges come to it.
- An open menu that gets other rows takes those it keeps to their new place. The others fold in between, and the glass
  goes along. The light behind a row lies on its row and never glides.

## What a press says

- All that can be pressed looks different while it is pressed: rows of sources and episodes, the disc of the next
  episode, the keys of the TV keyboard, the answers to a friend.
- When the result is not in sight, the button says it: "Watched", "Added", the speed that was chosen.
- When it takes a while, the thing that was pressed waits: the button of the menu for a trailer, the tray of a
  subtitle in its place.
- The second click of a double click belongs to what the first one was on. It does nothing to what opened since.
- A press beside the knob of a slider takes the knob there, and it can be held on from there.

## Into the bin

It is in `bin.rs`. The times and springs were measured in the recording.

- The page blurs and becomes its own color in 0.27 s. Up to three chosen cards stay sharp, get smaller and gather
  above the bin (response 0.25 s, damping 1). From 0.15 s on they drop into it one after another (0.30 s, 0.58).
  They pass in front of the words.
- Once it is confirmed they fall in 0.13 s, and the bin gives way a little. It stays empty for 0.15 s and leaves in
  0.25 s. The page behind it is without them already.
- After Cancel they fly back to where they are on the page by now.
- The focus starts at Cancel, so a second press of Delete takes nothing away.

A card that is chosen gets 6 % smaller and has a check mark. The bar with what can be done comes from below.

## To dust

What is taken out of "Continue watching" falls to dust. The model is a message that is deleted in Telegram. The numbers
were measured in two recordings, the shader is our own (`Dust.wgsl`).

- The card comes loose from the left to the right within about 0.3 s, some clouds of grains before others. The grains
  drift, rise and get smaller. The last one is gone after 2.33 s. All of it is drawn by the GPU in one call.
- The other cards wait for 0.4 s, until the dust is thin, and then close the gap with `moves()`. In Telegram they do
  not wait. There the ground stays calm, but here the next picture would shine through the dust.
- With the last card the whole row goes, together with its title.
- The dust flies above the others and goes along when the page is scrolled.
- With reduced motion the card is just gone.

In code it is `flow(id).dissolves(key)`. It is only for what the user took away with one click, and only for that one.
Cards that are gone for another reason fade, and several at once go into the bin.

## Keys and buttons

- A key goes down 3 points as it is pressed, almost at once (0.08 s), and comes back up with `moves()`. There is less to
  see of its front while it is down.
- "Press a key" is the same key, which gets wider and blue. A shortcut of several keys grows out of its place. The first
  key of a row is at the end, so a second one comes where there is room, and nothing else moves.

## A dialog that becomes another one

`turn_dialog` keeps the card and its place. The words change, the height and the field below them follow with
`moves()`. An action that can be done now takes its color in 0.12 s. The actions stay at the lower edge of the card
while that moves, those that leave as well as those that come.

## From one page to the next

- One page is mixed into the other in 0.14 s (`crossing()`), each with the ground it lies on. The two parts are one in
  all, so no place gets darker or brighter than it is on one of the two. Nothing slides.
- A picture that is there in a small size already is shown in that size. The right one goes over it in 0.2 s
  (`sharp.rs`). It never begins from nothing again, since that is a flicker as well.
- The shade below the words of the large picture is seen as much as the picture is.
- The blur below the bar belongs to the page it is on. It crosses with the pages and never jumps to the value of the
  new one.

## Categories

The page blurs and darkens, and the names come up from below in the middle of it. The chosen one has a check mark. The
button then has the name of the category, and an × to leave it comes beside it. The large picture changes in 0.3 s,
since somebody waits for it. It takes 0.7 s when it changes by itself. A dot of the banner takes 0.3 s as well, and one
pressed on the way goes on from what is seen.

## A download that begins

It is in `dial.rs`. One ring tells all of it, and there is never a second one for the same download.

- The size of the chosen source becomes a ring that turns. It stays there for 0.42 s, so that one sees it begin.
- The sources go back, and the ring flies in an arc to the episode it belongs to, or beside the buttons of a film.
  That takes 0.62 s.
- There it stops turning and closes as the file arrives. At the end it becomes a disc with an arrow.
- Over the mouse it shows what a click does. That is to pause, to go on or to try again. After the click one mark passes
  over into the next, and the color and the strength of the ring go along. The bar and the words in the library do the
  same.
- A small one is in the bar at the top while anything downloads. It leads to the downloads in the library.

## A row that becomes a grid

A search that finds only one group of titles gives it the whole page. The row waits until nothing else is looked for,
so it never becomes a grid and a row again. The cards that were seen whole stay where they are. All others come where
they belong in the grid, and none flies over another one.

## A week that becomes a month

It is in `week.rs`. One number, the zoom, says where everything is between the two, so fingers can hold it anywhere.

- The week becomes one row of the month. Its cards shrink into the small pictures, its numbers go to the middle of
  their days, and the names of the days go above all rows. None of them is there twice.
- The other weeks come from above and below. They are gone before they reach the names of the days.
- Let go, it goes on with `travels()` from the speed it had. With reduced motion one fades into the other.
- A click on a day opens its week. From one month to the next it slides, as weeks do.

## A menu of a button without glass

Such as those in the bar of the player. The glass of the menu comes out of nothing and melts away again on the way
back, so that no disc of glass is ever left at the button.

## Into a film and back

It is in `curtain.rs`, and the player has it from the click to the way back.

- The picture of the card grows until it fills the window. It blurs and darkens on the way, and its logo goes to
  the middle. The card is gone from the page until it is back.
- The logo fills with light from the left as the film gets nearer: looked for, found, first parts, started. It
  creeps on within a step. It only gets less when a film is lost or another one is looked for.
- The film is seen once the logo is full. The controls come with it.
- On the way back the picture covers the film first, and then goes to where the card is by now. If there is no
  such card any more, it fades.
- A film that failed goes back to its card. "Other Sources" goes to the list instead, and nothing flies.
- The window becomes dark and full only when the picture fills it, so the page does not change in sight.

Where Polarity is different, on purpose:

- A page does not slide. On a wide window 30 % of the width would be 600 points.
- A tray is in the middle of the window, as there is no edge the thumb is at.
- A tray that comes from a button takes `travels()`, because its way is that of a card and not that of a sheet.
- What is done with the keyboard all day (moving the focus, typing in the search) does not wait for anything.
- What the mouse holds follows it one to one. The bars of the player glide only after a jump, and their times roll.
- What shows where the mouse is, such as the time above the bar of the player, is there at once and never glides.
  The same goes for the light behind the row of a menu and for the marker on the timeline of the ratings.

And always:

- Every movement can be turned around on its way, and keeps its speed.
- With reduced motion things fade or are just there. Nothing travels. Menus and popovers fade where they open, and the
  mark of the tabs is on the chosen one at once.
- No work on the thread that draws. At 480 frames a second there are 2 ms for a frame.
- Text at rest lies on whole pixels.

## Read

- [Family Values](https://benji.org/family-values), Benji Taylor
- [Torph](https://torph.lochie.me), the text of Family as a library. 400 ms, `cubic-bezier(0.19, 1, 0.22, 1)`
- [Great animations](https://emilkowal.ski/ui/great-animations), Emil Kowalski
- [Invisible details of interaction design](https://rauno.me/craft/interaction-design), Rauno Freiberg
