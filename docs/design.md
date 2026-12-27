knob-timer · design notes · written 17 September 2026 · Part A brought up to date on 27 December 2026

# A timer you turn: where it stands, and how it gets three modes

The Waveshare knob board runs our Rust firmware: a pomodoro cycle you set with the knob, start with a tap and are told about by a buzz. This document is in two parts. Part A is what exists and what has been measured, so nothing below rests on guesses. Part B is the plan for how a simple timer, the pomodoro and a breathing pacer share one device with three gestures, and records the thirteen decisions that plan needed.

Everything here is in the repository: this page, the figures in `figures/` and the screenshots in `faces/`. Part B was written as a proposal to the person the device is built for, called the owner below: each decision came with its options and a recommendation, and the owner then chose. Both are kept as they were, so the record shows where the recommendation was followed and where it was not. What could not be verified is marked as such.

| Part A · where it stands | Part B · three modes |
|---|---|
| A1 [The device](#a1-the-device)<br>A2 [What is on the screen today](#a2-what-is-on-the-screen-today)<br>A3 [How the code is split](#a3-how-the-code-is-split)<br>A4 [One pass of the loop](#a4-one-pass-of-the-loop)<br>A5 [The knob, as measured](#a5-the-knob-as-measured)<br>A6 [Gestures and states](#a6-gestures-and-states)<br>A7 [The alarm](#a7-the-alarm)<br>A8 [Measured, borrowed, unknown](#a8-measured-borrowed-unknown) | B1 [The brief](#b1-the-brief)<br>B2 [Getting between modes](#b2-getting-between-modes)<br>B3 [One shape for every mode](#b3-one-shape-for-every-mode)<br>B4 [The three modes in detail](#b4-the-three-modes-in-detail)<br>B5 [Breathing: the hard part is frames](#b5-breathing-the-hard-part-is-frames)<br>B6 [Settings, and keeping them](#b6-settings-and-keeping-them)<br>B7 [Build order](#b7-build-order)<br>B8 [All thirteen decisions](#b8-all-thirteen-decisions) |

## Part A · Where it stands

### A1. The device

A round 360 × 360 touch screen in a metal puck (Waveshare’s description; the 800 mAh cell is from its listing too), with a knob ring around it. Inside, an ESP32-S3 runs our firmware. The board carries a second microcontroller for Bluetooth audio that we do not use; it runs its own factory firmware regardless.

Three facts shape every design choice further down. **The knob turns but does not press**, so anything that is not a turn comes from the touch screen. **There is no speaker**; the vibration motor is the only alarm. And **there is no clock chip**, so the device knows durations, not the time of day.

![Hardware block diagram: the ESP32-S3 in the middle, display, touch controller and motor driver on the left, knob, second chip and USB-C socket on the right, battery below.](figures/01-hardware.svg)

**Figure 1.** What is wired to what. Solid boxes are parts the firmware talks to and has seen working on our own unit; the dashed ones (the second chip, the battery) it has never touched, and the USB socket is the host’s business. The monospaced grey lines are pin numbers and bus addresses; “upstream” marks a fact taken from teetotum’s measurements rather than ours.

### A2. What is on the screen today

These are rendered by the simulator from the same drawing code the board runs, so they are what the panel shows (the grey corners are the simulator’s: the panel is round). Colour says which phase it is; what is left of the ring runs clockwise from twelve o’clock, so it drains anticlockwise back towards twelve; and the two lines of text say where you are and what a tap will do.

<table>
<tr>
<td align="center"><img src="faces/idle.png" width="120" alt="Focus 1 of 4, idle at 25:00, red ring full"><br><sub>focus, idle</sub></td>
<td align="center"><img src="faces/running.png" width="120" alt="Focus running at 15:42, red ring partly drained"><br><sub>focus, running</sub></td>
<td align="center"><img src="faces/paused.png" width="120" alt="Paused at 15:42, amber ring"><br><sub>paused</sub></td>
<td align="center"><img src="faces/done.png" width="120" alt="Focus done, 00:00, ring empty, tap for a break"><br><sub>done, alarm nagging</sub></td>
<td align="center"><img src="faces/short-break.png" width="120" alt="Short break running at 02:13, green ring"><br><sub>short break</sub></td>
<td align="center"><img src="faces/long-break.png" width="120" alt="Long break idle at 15:00, blue ring"><br><sub>long break, idle</sub></td>
</tr>
</table>

The digits are pictures drawn ahead of time from Wix Madefor Display SemiBold, with smooth edges (since 26 December 2026; until then a bitmap font). Each sits in a cell of one width, the narrow `1` in the middle of its cell, rather than being set at its own width: otherwise the whole clock would step sideways whenever a `1` came or went.

### A3. How the code is split

The rule that matters most: **behaviour lives in `timer-core`, looks live in `timer-ui`, and the two front-ends only carry input in and pixels out.** That is why the pomodoro cycle could be built and tested without touching the board, and why what the simulator shows is what the panel shows.

```mermaid
flowchart LR
  sim["<b>sim · on the desk</b><br/>wheel or arrows = knob<br/>mouse, Space, R = finger<br/>prints where the board buzzes"]
  fw["<b>firmware · on the board</b><br/>knob: interrupt → click counter<br/>touch: polled over I²C<br/>motor: plays the alarm<br/>own cargo project, esp toolchain"]
  subgraph shared["the same code on the desk and on the device"]
    core["<b>timer-core</b><br/>no_std, no dependencies<br/>Pomodoro: the cycle<br/>alert: when to buzz<br/>touch: tap, double tap, hold, swipe<br/>knob: click or spike<br/>host tests"]
    ui["<b>timer-ui</b><br/>no_std<br/>Face: all that the picture depends on<br/>draw(target, face)<br/>host tests"]
  end
  win["<b>a window</b><br/>SDL, 2× scale<br/>or PNG files"]
  panel["<b>the panel</b><br/>frame buffer in PSRAM,<br/>then QSPI, 22 ms"]
  sim -- "input + elapsed ms" --> core
  fw -- "input + elapsed ms" --> core
  core -- "state" --> ui
  ui -- "pixels" --> win
  ui -- "pixels" --> panel
```

**Figure 2.** Input flows in from the left, pixels out to the right. Only the two ends differ between the simulator and the board; the middle is shared, and it is the part with tests.

Two house rules fall out of this. Anything that appears on the screen has to be a field of `Face`, because both front-ends redraw when the face changes and only then. And both move time forward before they take input; both ask the alarm next (`timer_core::advance` does the two together), then take input, touch before knob, ask the alarm whether that input answered it (`Alert::answered`), and draw last. The firmware moves time forward once more before its second touch reading, between drawing and sending. The firmware’s pass, shown next, is the one that matters for timing. (Until 26 December 2026 the simulator took its input after drawing and sleeping, which charged a newly started countdown for the frame before the tap, sixty-fold at `--speed 60`.)

### A4. One pass of the loop

The firmware is a plain loop, not an async runtime. Most passes do almost nothing and then wait 10 ms (a busy spin, not a sleep: the chip is not saving power in it). A pass that redraws is the expensive one, and while it draws and sends, nobody is reading the touch screen. That blind stretch is what decides how short a tap can be and still be seen, and it is the number the breathing mode has to fight.

![Timeline of one loop pass. A pass with nothing to draw takes under a millisecond plus a 10 millisecond wait. A pass that redraws spends 20 to 37 milliseconds drawing and 22 milliseconds sending, with one touch reading in between.](figures/03-loop-pass.svg)

**Figure 3.** Drawn to scale at 12 px per millisecond. Measured on the board: 44 ms for an idle face (43 ms with the digit font before, which is what the figure draws), up to 59 ms for a running one (27 December 2026, current digits; 60 ms with the font before) (the arc costs more to draw). A redraw also follows any tap, hold or click that changes the face, not only the second hand. The knob is not affected: its clicks are latched by an interrupt, and the loop only collects the count.

### A5. The knob, as measured

The knob driver we borrowed counted a clockwise click up and straight back down: the display read 25, 26, 25, 26. Rather than guess, we flashed a recorder (`knobscan`) that timestamps every edge on both lines, and the cause was plain in the data.

![Measured knob waveform. The clockwise line goes low for 1 to 343 milliseconds per click. From about 130 to 290 microseconds after it rises, the other line shows a burst of 3 to 17 spikes, each 1 to 44 microseconds wide, in the recordings kept with the code.](figures/04-knob-waveform.svg)

**Figure 4.** Not to scale: the click is milliseconds (1 to 343 in the recordings: about 1 ms in a spin as fast as a hand manages, some 250 to 300 clicks a second, measured on 26 December 2026; 15 ms and up at an ordinary pace), the spikes microseconds, a factor of a hundred apart at an ordinary pace and still about twenty at full spin, which is exactly what the fix uses: a pulse counts if it lasted 600 µs (1000 µs until the fast spin was measured, which that spin’s shortest click cleared by 25 µs). 600 sits between the shortest click and the longest spike train on the quiet line (136 µs from first fall to last rise in the recordings kept with the code), with some 430 µs to spare on either side for an interrupt that is served late on one edge and on time on the other. The clicking line bounces a little at its own edges too, up to 61 µs, and in the anticlockwise spin shows one to three spikes about half a millisecond after its rise; the same rule ignores both. The rule lives in `timer_core::knob` and is tested by replaying the recording at interrupt latencies from 0 to 300 µs. After the fix the board logged +5 −5 +5 −5 exactly, and one clean run of +60 over what looked like two turns, hence 30 clicks a revolution; the count against a marked knob is still to do.

The method is worth keeping: when the board surprises us, flash a tiny recorder, get data, replay candidate rules against it on the desk, then fix. `hapticscan` did the same for the motor’s effect lengths.

### A6. Gestures and states

Five gestures exist: **turn**, **tap** (which carries where it landed), **double tap**, **hold** (a touch of 0.6 s or more), and **swipe** (a finger that gets 36 px from where it landed, in the direction of its farthest point). The recogniser (`timer_core::touch`, since 17 September) gives one answer per contact, ignores a finger that was resting on the glass at power-up, drops a contact that begins within 20 px of the edge of the glass as a grip, and needs a lift to last 30 ms and two readings before it believes it. A tap is answered only once a 300 ms window for a second tap has passed, so start, pause and answering the alarm come about 330 ms after the finger lifts: that is the price of the double tap (D12), and it is paid on every tap. A failed I²C read is not passed on as “no finger”, because two of them either side of a frame would split one press into two taps; only after three failures in a row is the glass taken as empty. The cycle treats a double tap as a tap until the skip is built; a swipe is only logged until there is a second mode. Tried by hand on 17 September: taps land where the picture says (the half-turn is confirmed), hold, double tap and swipes in both axes came out right, and a finger on the edge was silent. The same session showed that pressing or wiping the glass nudges the knob (a swipe logged two clicks, a double tap one, and in Idle that click changes the length), so a turn that arrives while a finger is on the glass, or within 300 ms of its lift, is dropped; a grip at the rim does not count.

```mermaid
stateDiagram-v2
  direction LR
  Idle: Idle — shows the full length
  Running: Running — counting down
  Paused: Paused — keeps what is left
  Done: Done — alarm nags
  note left of Idle
    turn: set this phase's minutes
    hold: give up the cycle
  end note
  Idle --> Running: tap: start
  Running --> Idle: hold: give up this phase
  Running --> Paused: tap: pause
  Paused --> Running: tap: resume
  Paused --> Idle: hold: give up this phase
  Running --> Done: time runs out
  Done --> Running: tap: next phase, already running
  Done --> Idle: turn: next phase, idle, and sets it<br/>hold: give up the cycle, back to focus 1
```

**Figure 5.** One phase, as built and host-tested. The knob does nothing while a phase is running or paused, on purpose: a sleeve brushing it must not change a running timer. From a running or paused phase, hold works in two steps, first the phase and then the whole cycle; from idle or done, one hold gives up the cycle.

![The pomodoro cycle drawn to scale: four 25 minute focus phases separated by 5 minute breaks, ending in a 15 minute long break.](figures/06-pomodoro-cycle.svg)

**Figure 6.** The cycle to scale at 6 px per minute. Each kind of phase remembers its own length; the knob sets whichever one is idle on the screen.

### A7. The alarm

One buzz is easy to miss from across a room, and an alarm nobody answers should not run a battery flat. So it sounds at once, repeats, gives up after five, and the firmware stops the motor the moment a tap, hold or turn takes the phase out of Done, except for a turn in the very pass the countdown finished in, whose one buzz plays out (since 27 December 2026 the alarm itself says when, `Alert::answered`, asked by both front-ends after the input of a pass and covered by host tests; the firmware’s part is one call to stop the motor. On 27 December 2026 a buzz was felt to stop part-way on the board when answered). A touch that was under way when the countdown ended is forgotten, so that a tap meant to pause does not start the next phase; the knob’s clicks from before the end are dropped with it, and so is a click still under way, since a turn means nothing while a countdown runs; and the alarm is asked before the input is heard. So nothing done before the end can answer the alarm, and the first buzz of a finished countdown is never cut in the pass it began in: the alarm does not let an answer cut a buzz it has only just begun, which covers the knob, and the touches were forgotten, so no reading of that pass can answer (a repeat answered in the very pass it fell due is started and stopped at once). The simulator does the same with what its window hands over in the pass a countdown finished in (all since 26 December 2026). The decision of *when* lives in `timer_core::alert` with tests; the firmware plays the pattern and the simulator prints `bzz bzz bzz`, and `alarm answered: motor told to stop` where the firmware stops the motor.

![Alarm timeline. Unanswered: five groups of three buzzes, 2.5 seconds apart, then silence. Answered at 3.1 seconds: the second group is cut short and nothing follows.](figures/07-alarm.svg)

**Figure 7.** To scale at 60 px per second. One group is three “strong buzz” effects of 198 ms with 120 ms gaps: 830 ms, timed on the board through the driver’s GO bit, which clears itself when a sequence ends.

### A8. Measured, borrowed, unknown

The board knowledge began as another project’s measurements of a different unit (teetotum-rs/firmware, credited in `docs/THIRD-PARTY.md`). Ours has already differed from theirs once, at the knob, so this table keeps the three kinds of knowledge apart.

**What has actually been exercised on the board by a person:** the knob, tap and hold, one countdown from 1:00 to zero, and the alarm by feel on the esp-hal 1.1 build, and again on the esp-hal 1.3 build on 26 December 2026, with a double tap and a spin of the knob as fast as a hand manages. The cycle of Figures 5 and 6, the two-step hold and the alarm being cut short exist in the code and have host tests (the cut-short since 27 December 2026); nobody has yet clicked through the simulator. A whole cycle was run on the board on 27 December 2026 in the firmware’s test build (`--features fast`, the countdown sixty times faster, the cycle in a little over two minutes of counting): the eight phases in order, the round label, an alarm left to nag five times and then quiet, alarms answered by tap and by knob, a buzz stopped part-way, and the two-step hold, read in the log and confirmed by hand. A cycle at real speed has not been sat through.

| What | Value | Standing |
|----|----|----|
| External RAM | 8192 KiB comes up in octal mode; the 253 KiB picture lives there | `measured` |
| Frame cost | 44 ms idle face (current digits, 26 December 2026), up to 59 ms running face (current digits, 27 December 2026); about 22 ms of it is the send at 40 MHz | `measured` |
| Knob | a click holds its line low ≥ 1 ms (1025 µs the shortest in a fast spin, 26 December 2026); spikes on the other line ≤ 53 µs (≤ 44 µs in the stretches kept in `timer_core::knob`), in trains of up to 20, the clicking line’s own bounce ≤ 61 µs; 30 clicks a turn by one +60 run, the marked-knob count still open | `measured` |
| Touch | CST816D at 0x15; zero failed reads in about eleven minutes of logs, so it does not seem to sleep | `measured` |
| Motor | calibrates in 200 ms; effect lengths: click 65 ms, strong buzz 198, alert 986 | `measured` |
| Motor enable on GPIO38 | upstream found it by scanning pins; ours calibrates with it high and has never tried it low | `borrowed` |
| Timekeeping | a 1:00 countdown took 59.9 s by the host’s clock, good to about a second | `measured` |
| Display at 80 MHz | upstream runs the same copying send path clean at 80 MHz: 14.4 ms a frame against 20.8 at 40. The wire halves; the 7.9 ms copy out of PSRAM does not, so expect about 15 ms here, not 11 | `borrowed` |
| Panel init table | 186 entries, copied from upstream, which proved them on the panel; its 181 manufacturer register writes are the ones Espressif publishes for this panel in esp-bsp, checked by `tools/check_panel_table.py` | `borrowed` |
| Touch reset on GPIO10 | we pulse it as upstream does and touch works; that it *is* the reset line is not proven | `unknown` |
| Battery and power | level sense on GPIO1, what the power button does, current draw, sleep: nothing measured | `unknown` |
| Second chip | still runs its Bluetooth audio firmware and presumably spends battery on it; nothing measured | `to do` |
| Calibration buzz | the motor calibrates, audibly, at every power-on because nothing is stored between boots | `to do` |


## Part B · Three modes on three gestures

**Status.** The thirteen decisions below were answered on 17 September 2026; each card shows the owner's answer under the recommendation, and B8 puts them side by side.

### B1. The brief

The owner asked for three things:

1.  **Simple timer.** Set a length, start it, get told when it ends.
2.  **Pomodoro.** Two lengths alternating, 25 and 5 minutes by default, with an option for a longer pause after a number of pairs, 4 by default.
3.  **Breathing pacer.** 5 s in, 6 s out, as the brief specified: 11 s a breath, about 5.5 breaths a minute. The brief named Mindsight’s pacer as the model. Theirs is a lamp with no screen or numbers that changes colour by phase, with 4-7-8, 5-5 and box-breathing patterns; the 5/6 pattern is the brief’s. What this takes from it: colour per phase, and hold phases as first-class from day one.

The second exists (A6), with the long break always on and the long break standing in for the fourth short one. The first is the pomodoro’s engine with the cycle taken away. The third is new in every respect: it animates continuously, which nothing here does yet, and it wants to work with your eyes closed.

The constraint is the input. Today there are three gestures and all three are taken in every state (written before build step 1 landed; there are five now, see A6). A fourth thing to say, *change mode*, needs either a new gesture or a new place to say an old one. And a gesture that costs nothing today, a hand resting on the glass, becomes expensive once it can change mode.

### B2. Getting between modes

Two designs are worth drawing. They differ in what they add: one adds a *level*, the other adds a *gesture*. Three cheaper variants are listed under D1 without a drawing.

![Two ways to switch modes. Option a adds a home level above the modes: the knob picks a mode, a tap enters it, a hold always goes up one level. Option b puts the three modes side by side and adds a swipe to move between them.](figures/08-mode-switching.svg)

**Figure 8.** The choice is between one more level and one more gesture. In **a** the rule “hold goes up” holds everywhere; in **b** the modes are siblings you cannot see until you swipe, and hold keeps its meaning inside each mode. Upstream measured the swipe reports on this chip: they arrive while the finger is down, in the panel’s mounting frame (180° from the picture), and about a third of wipes go unnamed, which is what the travel rule is for.

#### D1. How do you move between modes?

- **a.** A Home level above the modes. Knob picks, tap opens, hold goes up. Needs nothing new.
- **b.** Modes side by side, swipe left and right while idle. Needs the touch driver to report position and gesture, and a travel rule (position and the travel rule landed 17 September 2026; the chip’s gesture code is not used).
- **c.** Both: Home as the dependable way, swipe added later as a shortcut.
- **d.** Tap the label at the top of an idle face to step to the next mode. Needs touch position (the same change as D8 a), no new screen.
- **e.** A second, longer hold: 0.6 s keeps today’s meaning, 2 s goes to a mode picker. Needs nothing new, but the only feedback that you are holding long enough is the motor.

**Recommended: a**, and leave the door open to c or d once touch position exists. It uses only gestures already proven on the board, the knob is the natural selector on a device that is mostly knob, and a Home screen is also the place where “restart the cycle” and a settings entry can live without inventing gestures. Until D9 lands the device boots into the pomodoro, idle, so day-to-day use is unchanged: tap and it runs.

> **Decided 17 September 2026.** **b.** Modes side by side, swipe between them. “Let’s start with that.”

#### D10. What does leaving a mode do to it?

- **a.** One thing at a time. Going Home discards the open mode: a pomodoro at round 3 comes back at round 1. Simplest to build and to explain; “restart the cycle” is hold, tap. The cost: peeking at another mode mid-cycle throws the cycle away.
- **b.** Modes keep their state and keep counting while another is open. A pomodoro can run on while you set a timer; the alarm has to watch whichever mode finished, and the face has to say which one is speaking. Then restarting a cycle needs a gesture or a Home entry of its own.

**Recommended: a** to begin with, and treat b as the upgrade if the discard ever annoys. The timer, the pomodoro and the pacer are used at different times of the day; running two at once is not something the brief asks for.

> **Decided 17 September 2026.** **A third way, the owner’s:** leaving a mode *pauses* it and keeps its state. It neither counts in the background nor is discarded.

#### D11. How much damage can a hold do?

Today a hold of 0.6 s gives up a running phase, and a second one the cycle. A hand resting on the glass while you reach for the knob is a hold. With Home above the modes, two absent-minded holds change mode. And in a breathing session, the one mode meant for eyes closed, a hand on the device would end the session without a word.

- **a.** As today: 0.6 s is a hold, a hold in a running phase gives it up.
- **b.** A hold in a running phase *pauses* it, which is recoverable with a tap; only a hold from idle or paused goes up. Breathing ignores holds while running; any touch pauses it.
- **c.** Like b, and anything destructive needs 2 s rather than 0.6.

**Recommended: b.** Nothing you can do with one hand on the glass loses a 20 minute focus, and the rule is still one sentence.

> **Decided 17 September 2026.** **a.** A 0.6 s hold gives up a running phase, as today.

### B3. One shape for every mode

Whatever D1 turns out to be, the code wants the same change: today the front-ends hold a `Pomodoro`; they should hold an `App` that owns whichever mode is open, and every mode should answer the same three questions. Then the simulator and the firmware never learn that modes exist.

```mermaid
flowchart LR
  input["turn · tap · hold<br/>(+ position, swipe)<br/>elapsed ms"]
  app["<b>App</b> — owns the open mode; hold goes up<br/><br/>Home: which mode? (a selection)<br/>Timer: one length<br/>Pomodoro: the cycle (exists)<br/>Breathing: pattern over a session<br/><br/><i>each: handle(input) · tick(ms) · face()</i>"]
  face["<b>Face, mode-neutral</b><br/>accent colour<br/>ring: fraction, or a disc<br/>radius in whole pixels<br/>centre: clock, count, none<br/>label, hint, selection<br/><i>compared each pass; a change is a (partial) redraw</i>"]
  ui["<b>timer-ui</b><br/>draw_delta"]
  motor["<b>Motor</b><br/>alarm (nag or once) · cue · click"]
  settings["Settings in flash: lengths, pattern, last mode"]
  input --> app
  app -- "face" --> face
  face --> ui
  app -- "events" --> motor
  settings -.- app
```

**Figure 9.** The proposed shape. The real change to existing code is `Face`: it stops naming pomodoro things (phase, round) and describes a picture instead, so a breathing disc, a draining ring and a Home selection are the same kind of value to the front-ends.

Three things this has to get right that the drawing hides:

- **The draw contract changes.** Today `draw` clears the buffer and paints one face; a breathing disc that only repaints its rim needs the *previous* face too. If that delta lives in the firmware alone, the simulator stops showing what the board shows. So it goes into `timer-ui` as `draw_delta(target, previous, next)`, used by both front-ends, and the radius is a whole number of pixels: then “a change is a redraw” also caps the redraws at the rate the disc actually moves.
- **Text over a moving disc.** Glyphs are drawn transparent, so a rim erased under them eats their pixels. The rule: the word in the centre stays inside the smallest disc, the time-left stays outside the largest, and each is repainted only when it changes.
- **Who decides the alarm.** Today the alarm nags whenever a phase is `Done`. A breathing session ends with one soft buzz, so the event has to carry the policy: `Finished { nag: bool }`, or a per-mode alarm policy. Cues are events too; the modes decide, the front-ends play.

### B4. The three modes in detail

|  | Timer | Pomodoro | Breathing |
|----|----|----|----|
| Knob, idle | length, 1–99 min | length of the phase shown | session length in minutes; 0 = open-ended |
| Tap | start · pause · resume · dismiss | start · pause · resume · next phase | start · pause · resume |
| Hold (D1 a, D11 b) | running → paused; idle or paused → Home | running → paused; idle or paused → Home; done → Home | ignored while running (a touch pauses); idle or paused → Home |
| At the end | the alarm, until dismissed | the alarm, until the next phase is started | one soft buzz, no nagging |
| Screen | draining ring, MM:SS | as today: colour by phase, `FOCUS 2/4` | a disc that swells and sinks, coloured by phase; small time left |
| Other settings | none | break, long break, how many focuses before it (0 = never) | seconds in, hold, out, hold; cues on or off; session |
| New work | small: the engine exists | small: make the long break a number; a way to skip a break (D12) | large: see B5 |

Two details the table hides. The label “FOCUS 2/4” is a table of four strings today; once the count can be anything, it is assembled digit by digit like the clock. And the pomodoro engine cannot skip a break at all: tap moves on only from Done, a hold in a running break rewinds it, and the knob does nothing while it runs.

#### D2. Pomodoro: is the long break on from the start, and where does it go?

- **a.** On. After every 4th focus the long break, 15 minutes, *replaces* that round’s short one, as the technique is usually described and as built. Setting the count to 0 turns it off.
- **b.** Off. Plain 25 / 5 alternation until you switch it on.
- **c.** On, but the long break comes *after* the 4th short break: 4 full pairs, then the long pause. This is the literal reading of “after 4 pairs”.

**Recommended: a.** The brief’s wording could mean either a or c and either on or off, so this one is genuinely the owner’s; a is what exists.

> **Decided 17 September 2026.** **a.** On, replacing every 4th short break; 0 turns it off.

#### D3. Pomodoro: what happens when a phase ends?

- **a.** It stops and nags; the tap that answers it starts the next phase. (Built.)
- **b.** It buzzes once and rolls straight into the next phase, hands-free.
- **c.** A setting, defaulting to a.

**Recommended: a.** A break should begin when you have actually put the work down. Choosing b or c brings back the one piece of engine work that a made unnecessary: carrying the overshoot across a boundary.

> **Decided 17 September 2026.** **a.** A finished phase stops and nags; the tap that answers it starts the next.

#### D12. Pomodoro: how do you skip a break?

- **a.** You cannot; sit it out or give the cycle up.
- **b.** A hold during a running break skips to the next focus (breaks are the one phase where “give up” and “move on” mean the same thing).
- **c.** A turn during a running break skips it; the knob is otherwise idle while running.

**Recommended: b.** It needs no new gesture and cannot fire by accident in a focus.

> **Decided 17 September 2026.** **A fourth way, the owner’s:** a *double tap* skips the current phase, focus or break.

#### D4. Timer: minutes only, or finer?

- **a.** Whole minutes, 1–99, one click each. (What the knob does today.)
- **b.** Finer below five minutes (15 s steps), whole minutes above.

**Recommended: a** to begin with. At 30 clicks a turn, 25 minutes is under one revolution. Tea-timer precision can come when someone wants it.

> **Decided 17 September 2026.** **a.** Whole minutes.

### B5. Breathing: the hard part is frames

The model is easy: a pattern is a list of phases with lengths (in, hold, out, hold), and a pure function turns elapsed time into “which phase, how far through”. It will be tested on the desk like everything else. What is hard is showing it. Every face so far changes once a second; a breath has to move smoothly, and A4 says a full redraw costs 44–60 ms with the touch screen unread for most of it.

![The breathing curve: the disc's radius rises over five seconds, falls over six, and repeats, with a motor cue at each turn.](figures/10-breathing-curve.svg)

**Figure 10.** Two breaths of the 5/6 pattern, with the disc’s radius running from 50 to 150 px. The disc eases in and out rather than moving at a constant rate, which is what makes a pacer feel like breathing and not like a progress bar. Eased, the edge moves 20 px/s on average but **31 px/s at its fastest** (26 on the out-breath): steps of at most 2 px need 16 frames a second, steps of 1 px need 32.

| Way of drawing a breath | Draw | Send | Wait | Frame | Roughly | Standing |
|----|----|----|----|----|----|----|
| Today’s pomodoro face, for reference: clear, arc, text, send everything | 20–37 ms | 22 ms | 10 ms | 52–69 ms | 14–19 fps | `measured` |
| A breathing face drawn the same naive way: clear, filled disc, text, send everything | about 19 ms | 22 ms | 10 ms | about 51 ms | about 20 fps | `estimate` |
| Repaint only the rim that changed; send the rows the disc spans | under 3 ms | about 18 ms | 10 ms | about 31 ms | about 32 fps | `estimate` |
| The same, sending four small windows around the rim instead of whole rows | under 3 ms | about 2 ms | 10 ms | about 15 ms | about 65 fps | `untried` |
| Rows the disc spans, with the display clock at 80 MHz | under 3 ms | about 13 ms | 10 ms | about 26 ms | about 38 fps | `borrowed` |

What the table rests on. The 22 ms send is measured; 300 of 360 rows is 18 ms of it, and a full-width band is a contiguous slice of the buffer, so that row needs no new bus code. A one-pixel rim is at most about a thousand pixels drawn as scanlines, well under a millisecond, and the arc maths that makes today’s face slow is gone: 3 ms is generous. The 10 ms “wait” is a busy spin the loop does every pass; for an animating mode it should become “wait until the next radius step is due”, which lifts every row. The window row is the big lever, but no partial window has ever been sent to this panel, by us or by upstream, and the controller’s memory is 360 × 390, so an off-by-one shows as a shifted band: it is the first thing the throwaway binary measures. The 80 MHz row uses upstream’s measurement (14.4 ms a full frame against 20.8 at 40 MHz; the copy out of PSRAM does not get faster), not a halving. There is no step between: the chip makes the display clock by dividing 80 MHz by a whole number, so after 40 comes 80. Nothing in the plan needs it; 40 MHz is measured clean on our unit and stays. The second row of the table, at about 20 frames a second, would already give 2 px steps; the third row gives 1 px.

#### D5. Breathing: what does the screen show?

- **a.** A filled disc that swells and sinks, coloured by phase, the word IN or OUT (or HOLD) in the centre, and a small time-left near the bottom.
- **b.** A ring that fills on the in-breath and drains on the out-breath, like the timer’s ring.
- **c.** The disc alone, coloured by phase. No words, no numbers: closest to the lamp the brief named.

**Recommended: a**, built so that c is one setting away. A disc reads from across a desk and in the corner of an eye; a ring is a progress bar, and watching a progress bar is not restful.

> **Decided 17 September 2026.** **a.** A disc coloured by phase, IN / OUT / HOLD, small time-left.

#### D6. Breathing: what does the motor do?

- **a.** Nothing. Visual only.
- **b.** A soft cue at each turn. The driver’s ROM has 48 ramp-up and ramp-down effects (numbers 70–117, in every library including the LRA one). Their lengths are not published; TI’s own scope trace of one shows about half a second, so a cue is a short event, not a swell over the breath.
- **c.** A continuous swell that follows the breath. The driver’s real-time mode holds an amplitude until it is changed, so this is ten to twenty small writes a second, not a bus problem; the cost is the motor running for minutes on end, at tens of milliamps while it drives.

**Recommended: b**, with a setting for a. Eyes-closed use is the point of a pacer you can hold. Two things to do first: time the ramps and the “smooth hum” effects with `hapticscan`, and put the driver into standby between cues (4 µA against 0.5 mA awake).

> **Decided 17 September 2026.** **b.** A soft cue at each turn.

#### D7. Breathing: how does a session end?

- **a.** A length set by the knob, 5 minutes to begin with, ending in one soft buzz and no nagging. Turning the knob down to 0 makes it open-ended, until you tap.
- **b.** Open-ended only: it breathes until you tap.

**Recommended: a.** The screen stays a timer at heart, and open-ended is one click below one minute.

> **Decided 17 September 2026.** **a, with one change:** the open-ended setting shows an infinity sign, not a 0.

### B6. Settings, and keeping them

The knob can only edit one number at a time, and B4 lists up to six per mode. Two ways to reach the others:

#### D8. How do you reach a mode’s other settings?

- **a.** Tap the *label* at the top of an idle face to step through its fields (focus 25 → break 5 → long 15 → every 4); the knob edits the one shown. A tap anywhere else still starts. Needs touch position, which the chip gives us and we throw away today (no longer: build step 1 landed on 17 September 2026); the same change also lets us ignore grip touches at the rim and makes D1 b and d cheap.
- **b.** A “setup” entry for each mode on the Home ring, opening a plain list: turn moves, tap edits, hold leaves. Needs D1 = a.
- **c.** Not on the device yet: defaults in code, revisit once the modes exist.

**Recommended: a, and build the touch-position change early** (B7 step 1) because three other decisions lean on it. The pomodoro already lets the knob set whichever phase is idle on screen, which covers three of its four numbers with no interface at all.

> **Decided 17 September 2026.** **a.** Tap the label to step through the settings.

#### D9. When do settings start surviving a power cycle?

- **a.** With the modes: lengths, pattern and last mode go to flash.
- **b.** Later. Everything resets to defaults at power-on for now.

**Recommended: a, as its own step after the modes work.** What it involves, so that the estimate is honest:

- The flash layout espflash gave us has a 24 KiB partition labelled `nvs` at 0x9000 that nothing uses; a private record there (magic, version, checksum, written to two 4 KiB sectors in turn) survives a power cut mid-write, and is what upstream does. It does not have to speak the NVS format.
- Writing flash needs two more crates from the pinned esp set (`esp-storage`, `embedded-storage`), and the board on the desk when they go in.
- An erase or write runs with the flash cache off and interrupts masked: tens of milliseconds, and during them the knob’s interrupt cannot run and the touch screen is unread. So saves happen when nothing is being turned: on tap-to-start, on leaving a mode, or after a couple of seconds idle, never per click. Two sectors at roughly a hundred thousand cycles each is more than a lifetime of that.
- The motor’s calibration does *not* need this. The three values it produces are constants of this unit and are in every boot log already; writing them back instead of calibrating is what TI documents, and it ends the buzz at power-on today. That is step 0 in B7.

> **Decided 17 September 2026.** **b.** Not yet; defaults at power-on.

#### D13. What does the screen do during a 25 minute focus?

The backlight is on or off today, at full brightness, and nothing about the battery has been measured. An LCD does not burn in, so this is about battery and about what a touch means afterwards.

- **a.** On throughout; the ring is the point of the device.
- **b.** Dims after a while and wakes on any touch, and that first touch does nothing else (so waking cannot pause the timer).
- **c.** Decide after the power measurement says how much it matters.

**Recommended: c**, with b as the likely answer. It changes what a tap means, so it is a decision rather than a tweak, but it is a decision that wants a number first.

> **Decided 17 September 2026.** **c.** After the power measurement.

### B7. Build order

Each step ends with something you can try, in the simulator first and then on the board. The order respects who leans on whom: touch position comes early because three decisions lean on it, and persistence is deferred (D9 = b). With the decisions in, step 3 switches modes by swipe rather than through a Home level, and step 4 includes the double-tap skip.

0.  **End the buzz at power-on.** Write back one measured set of calibration values instead of calibrating; no flash writing needed. An hour.
1.  **The touch driver hands over position; `TouchTracker` makes the gestures** and learns where a tap was; grip touches at the rim are ignored. Enables D1 b/d and D8 a. **Landed 17 September 2026.**
2.  **Mode-neutral `Face` and `draw_delta`, and an `App`** holding the pomodoro alone. Nothing looks different; the front-ends stop knowing what a pomodoro is. The new face is to carry a radius and a selection from the start, so that steps 3 and 5 do not reopen it.
3.  **Home, and the simple timer** as the second mode. Mode switching, what leaving does, and what holds do become real (D1, D10, D11).
4.  **Pomodoro’s long break becomes a number** that can be 0, and a break can be skipped (D2, D3, D12).
5.  **Breathing on the desk:** the model with tests, and the disc in the simulator, where frame rate is free (D5).
6.  **Breathing on the board:** a throwaway binary measures the partial window, the ramp lengths and the loop with pacing instead of the fixed wait; then build it, and add the cues (D6, D7).
7.  **Settings in flash** (D9), then reaching them on the device (D8), then the screen policy once power is measured (D13).

Left out on purpose: measuring battery and power, putting the second chip to sleep, a clock mode, the motor’s strength as a setting, what happens on a low battery.

### B8. All thirteen decisions

|  | Question | Recommended | Decided |
|----|----|----|----|
| [D1](#d1-how-do-you-move-between-modes) | Moving between modes | a · a Home level; hold goes up | b · swipe between modes |
| [D10](#d10-what-does-leaving-a-mode-do-to-it) | What leaving a mode does to it | a · one thing at a time; leaving discards it | pause it and keep its state (a third way) |
| [D11](#d11-how-much-damage-can-a-hold-do) | How much damage a hold can do | b · a hold while running pauses; only from idle or paused does it go up | a · as today |
| [D2](#d2-pomodoro-is-the-long-break-on-from-the-start-and-where-does-it-go) | Long break on from the start, and where | a · on, replacing every 4th short break, 0 = off | a |
| [D3](#d3-pomodoro-what-happens-when-a-phase-ends) | When a pomodoro phase ends | a · stop and nag; tap starts the next | a |
| [D12](#d12-pomodoro-how-do-you-skip-a-break) | Skipping a break | b · a hold in a running break skips it | a double tap skips the phase (a fourth way) |
| [D4](#d4-timer-minutes-only-or-finer) | Timer resolution | a · whole minutes | a |
| [D5](#d5-breathing-what-does-the-screen-show) | Breathing screen | a · disc coloured by phase, IN / OUT / HOLD, small time-left | a |
| [D6](#d6-breathing-what-does-the-motor-do) | Breathing and the motor | b · a soft cue at each turn, after timing the effects | b |
| [D7](#d7-breathing-how-does-a-session-end) | How a breathing session ends | a · knob-set length, 0 = open-ended, one soft buzz | a, with ∞ for open-ended |
| [D8](#d8-how-do-you-reach-a-modes-other-settings) | Reaching other settings | a · tap the label; build touch position early | a |
| [D9](#d9-when-do-settings-start-surviving-a-power-cycle) | Keeping settings across power-off | a · as its own step after the modes | b · not yet |
| [D13](#d13-what-does-the-screen-do-during-a-25-minute-focus) | The screen during a long phase | c · decide after measuring power; b is the likely answer | c |

Decided on 17 September 2026. The recommendations are left as they were made, so the record shows where they were followed and where they were not: two of the thirteen answers were options the document had not offered, and both are better than what it did.

------------------------------------------------------------------------

*knob-timer design notes. Written on 17 September 2026 and revised the same day after review; Part A was brought up to date with the code on 26 and 27 December 2026. Converted from the HTML original to Markdown on 22 September 2026 so that GitHub shows it in place: the graphs are Mermaid blocks, the to-scale figures SVG files in `figures/`, the screenshots PNGs in `faces/`. Source of truth for behaviour is the code and its tests; where this document and the code disagree, the code is right and this page is stale.*
