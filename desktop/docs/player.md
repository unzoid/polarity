# The player

One bar, and nothing on the film that isn't used. Point at something and what belongs to it appears right above.

## Rules

- **The film is never darkened.** The glass itself is dark enough: white on it has a contrast of about 4.5 to 1, even
  over snow (`GlassVariant::Film`).
- **One piece of glass for one place.** The way back and what plays are one button in the upper left, which is lit, pressed and ringed as a whole. All else is in the
  bar. The buttons inside it have no glass of their own, only a light below the one that is pointed at.
- **What leaves is not woken.** Nothing shows the controls again once the film is on its way out.
- **Nothing travels on hover.** The light and the label are at the next button at once. Gliding looked slow.
- **One frame.** Everything stands 40 points from the sides and 24 from the top and the bottom. At 16:9 the bar lies in
  the black edge of a wide film.
- **An offer never floats.** Skip Intro and the next episode are above the end of the bar, and at the side of the
  window while there is no bar. They glide between the two in 0.32 s and keep their height. One at the side waits there
  for a mouse that is already beyond the bar, so that nobody has to run after it.
- **Edges are targets.** What stands beside the edge of the window takes presses up to it. In full screen the lower
  left corner plays and pauses.
- **Only what was asked for appears.** A key shows what it did and not all controls. A jump with the arrows or
  the wheel says at the top how far it went, and adds up while more follow.
- **The keys always belong to the film.** Also after a click on a button that is hidden again, and with a title page
  open behind it.
- **Nothing holds up pause.** mpv does one order after another, so it never gets one that waits for a server. The app
  fetches subtitles itself and hands over a file (`timing.rs`).
- **What can't be known is said in words.** Every symbol tells its name and its key after 0.35 s, the next one at once.
- **A wrong click can be undone.** After a jump of more than a minute there is a way back for 30 seconds.
- **A film that fails tries another source.** Up to three, from the same place, and never a torrent in place of a link.
  Only then it says why nothing plays. It can be turned off in Settings, Playback.
- **Holding the mouse down on the film speeds it up.** After 0.4 s, until it is let go, and the click that ends it does
  not pause. It does nothing in a watch party. There is no key for it yet.
- **The screen stays on.** The computer does not sleep while a film plays or the next episode is looked for, and may
  again once it is paused, fails or is closed. On Windows mpv does this as well, inside the app it does not.
- **Nobody waits for the next episode.** It is ready before this one ends (below).
- **Credits are skipped only if somebody wants that.** A scene of more than 15 s after them is still shown.

## Which subtitles and audio are chosen

`written.rs` decides, in this order.

1. If only foreign lines are wanted and the audio is in the first language, forced subtitles or none.
2. Whole subtitles in the first language, from the film or else from an add-on.
3. The same in the fallback language.
4. Forced ones, as nothing else is there.

Tracks with descriptions of sounds come last if those are hidden, and mpv takes the descriptions out of what is left.
Night Mode evens out the sound (`EVEN` in the backend's `player.rs`). It does nothing for sound that is left to a receiver.

## The next episode

Two minutes before it is offered the app looks for it (`ahead.rs`), as the add-ons and the check of a link take seconds.

1. The add-ons are asked, and a source like this one is chosen. A link is checked, and up to three others take the place
   of one that fails. Its intro and subtitles are asked for as well.
2. mpv gets the link as the second entry of its list (`Player::line_up`). It opens it once it has read all of this
   episode, so the two never share the connection.
3. When it begins, the picture covers the film in 0.2 s, mpv changes behind it, and the picture goes. Nothing is said
   unless that takes more than 0.7 s.

- A torrent is only chosen ahead. Nothing of it is opened or fetched before it plays.
- A checked link counts for five minutes. After that it is checked again. One that ended all the same is looked for anew,
  and only then another source is tried.
- Who goes on while it is still looked for waits for that same answer, and nothing is asked twice.
- mpv lines a link up only if it needs the same headers as this one. Others are still found and checked ahead.
- Each film has a number, and what mpv tells about another one is left out. Otherwise the last seconds of an episode
  would be kept as the place in the next one. mpv also tells only what is different, so it is asked for all of it anew.

## Picture in picture

The button beside full screen, or `I`, makes the window of the app small and keeps it above all others (`small.rs`).
It stays the same window, so the film goes on without a gap and keeps its HDR.

- Play, the two jumps and the timeline are all that is left. A button on the upper left goes back, one on the upper
  right ends the film. On a Mac they change sides.
- The film itself moves the window. A double click or Escape goes back, also to full screen or a maximized window.
- It has the shape of the film, and takes that of the next episode. It comes up where the last one was.
- Wayland lets no app keep a window on top, so the button is not there.

## Where subtitles are

Options below the subtitles has a button that lets the words be dragged where somebody wants them (`placer.rs`, `place.rs`). There
are no numbers to set.

- They snap to the sides, the middle, the edges of the picture and the black bars. Alt lets go of all of it. The arrows
  move them too, Tab changes to the other language, Escape takes everything back.
- Two languages also snap to each other. Then they are one block, and stay in that order however many lines are said.
- What is dragged is drawn by the app in the same font, size and place as mpv draws it. Afterwards mpv draws it again.
- Styled subtitles keep their own places until somebody moves them. Songs and signs always do (`spots.rs`).
- Words that would be behind the title or the bar move aside while those are shown.

## Why it is built like this

| What people do | What follows |
|---|---|
| They look at the time that is left again and again ([NN/g](https://www.nngroup.com/articles/instructional-video-guidelines/)) | It is always in the bar. A click shows the length |
| They find a scene up to 72 % faster with pictures that come at once, even small ones ([Swift, CHI 2012](https://www.research.autodesk.com/publications/swift-reducing-the-effects-of-latency-in-online-video-scrubbing/)) | The timeline has pictures of every film (`stills.rs`) |
| They press Skip Intro 136 million times a day at Netflix ([Netflix](https://about.netflix.com/news/looking-back-on-the-origin-of-skip-intro-five-years-later)) | It also works by the names of the chapters |
| They turn subtitles on more than ever ([NPR](https://www.npr.org/2025/04/17/nx-s1-5346742/)) | Subtitles and audio are one panel, one click away |
| They misread symbols without words ([NN/g](https://www.nngroup.com/articles/icon-usability/)) | The label comes to the symbol |
| They hit a target that grows as fast as one that was large all along ([McGuffin and Balakrishnan](https://www.dgp.toronto.edu/~ravin/papers/chi2002_expandingtargets.pdf)) | The timeline is thin and grows when pointed at |

## Pictures for the timeline

They come from Seekr if there is a key for it. Otherwise a second mpv makes them from the film: it goes to the nearest
picture that can be decoded by itself and hands on a small copy. It starts when somebody points at the timeline, ends
20 seconds after the last wish, and has a lower priority than all else. It leaves a film alone when

- it is a torrent, which has better things to fetch,
- it comes from a link and less than 20 seconds of it are loaded,
- opening it took more than 12 seconds, or a picture more than 5.

HDR is turned into the colours of an ordinary screen here, as mpv would cut what is bright. Films with Dolby Vision
profile 5 have no pictures, because their colours are only known to the main player.
