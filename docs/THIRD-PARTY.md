# Third-party code

## teetotum-rs/firmware

<https://github.com/teetotum-rs/firmware>, commit `1930984a2017f252b3c8e11c7d7395d4ca02404b`
(2026-09-16). Copyright (c) 2026 Stefan Grühn. Licensed MIT OR Apache-2.0. Both texts are
kept here, unchanged, as [`teetotum-LICENSE-MIT`](teetotum-LICENSE-MIT) and
[`teetotum-LICENSE-APACHE`](teetotum-LICENSE-APACHE). Upstream has no NOTICE file. Each file
below that contains upstream code says so in its header and lists what was changed.

| File here | From | What was done |
|---|---|---|
| `firmware/src/board/panel.rs` | `teetotum/src/panel.rs` | Copied. Header rewritten to say where the values are published; one sentence that named a file we do not have reworded; three comments now say “generic” where they compare with Espressif's other table. |
| `firmware/src/board/display.rs` | `teetotum/src/display.rs` | Adapted. Removed: the zero-copy DMA path, the cache and measurement helpers, `apply_config`, the `fill_*` and `pixels_*` calls. `register` made private. The transfer size made a field, so `send_pixels` cuts a frame into transfers itself where upstream's sends one. |
| `firmware/src/board/encoder.rs` | `teetotum/src/encoder.rs` | Adapted. Kept: the interrupt that latches into a counter. Removed: position tracking, `PULSES_PER_REVOLUTION`, `Drop`. Lines renamed by direction. The rule for what counts as a step replaced with a pulse-width test (`timer_core::knob`, ours), after upstream's rule miscounted on our board. |
| `firmware/src/bin/main.rs` | `firmware/src/bin/knob.rs`, `teetotum/src/screen.rs` | The bring-up sequence (DMA buffers, QSPI pins, panel init and its waits, the PSRAM block) follows upstream's, some lines verbatim; the DMA buffer setup was rewritten for esp-hal 1.3 (`dma_rx_buffer!` / `dma_tx_buffer!`). The main loop is ours. |
| `firmware/src/board/touch.rs` | `teetotum/src/touch.rs` | Two register constants with their comments are verbatim; the reset timing and the protocol are upstream's findings. The rest is ours. |
| `firmware/src/board/haptic.rs` | `teetotum/src/haptic.rs`, `docs/hardware/haptics.md` | The start-up order and three findings are upstream's (GPIO38 is the enable line, never write the reset bit, the actuator is an LRA). The code is ours. |
| `firmware/src/board/framebuffer.rs` | `teetotum/src/framebuffer.rs` | Written here, to the same shape: a picture in PSRAM handed over as a slice, stored big-endian. |
| `crates/timer-core/src/touch.rs` | `Taps` in `teetotum/src/touch.rs` | The rule (one answer per contact, a hold is not also a tap), the 600 ms hold time and the travel rule for swipes are upstream's. The code is ours. |

The pin table in `firmware/src/board/mod.rs` restates facts from upstream's `docs/hardware/`,
which upstream credits in turn to KrX3D's ESPHome configuration for this board.

## Espressif esp-bsp: the panel's register values

The 181 manufacturer register writes in `firmware/src/board/panel.rs` are, entry for entry,
the table Espressif publishes in [esp-bsp](https://github.com/espressif/esp-bsp) for another
board with the same ST77916 panel: `bsp/esp_vocat/priv_include/disp_init_data.h` at commit
`5cd3119c7031aba26f6297eca58ad142993908b3` (2026-03-13), Copyright 2026 Espressif Systems
(Shanghai) CO LTD, licensed Apache-2.0 (the text is [`LICENSE-APACHE`](../LICENSE-APACHE) at
the root). `tools/check_panel_table.py` compares the two and CI runs it. The five entries
around them are standard display commands.

Upstream teetotum did not take the values from there: its author found them in the firmware
the board ships with, and Waveshare's own demo source for the board carries the same table
without a licence. They are the same numbers by all three routes; the Apache-2.0 publication
is the one this repository relies on for the right to carry them.

## Fonts

**The clock's digits** are Wix Madefor Display at its SemiBold weight (600), Copyright 2023 The Wix Madefor
Project Authors (<https://github.com/wix/wixmadefor>), licensed under the SIL Open Font License,
Version 1.1. The font file and the licence text are in `crates/timer-ui/fonts/`
(`WixMadeforDisplay-Variable.ttf`, which is Google Fonts' `WixMadeforDisplay[wght].ttf` under
a plainer name, and `WixMadeforDisplay-OFL.txt`), as taken from
[Google Fonts](https://github.com/google/fonts/tree/main/ofl/wixmadefordisplay); the licence
declares no reserved font name. `tools/make_digits.py` draws the ten digits and the colon
from it into `crates/timer-ui/src/digits.rs`, which is what the face is built with. Those
pictures are a modified version of the font in the licence's terms and stay under the OFL,
whatever licence the code around them has.

**The two lines of text** are X11 Helvetica (`u8g2_font_helvB18_tr`, `u8g2_font_helvR14_tr`)
as packaged by [u8g2-fonts](https://crates.io/crates/u8g2-fonts) from the
[U8g2](https://github.com/olikraus/u8g2) project's
[Adobe X11 group](https://github.com/olikraus/u8g2/wiki/fntgrpadobex11). They come under the
Adobe/DEC permission notice, kept here as [`LICENSE-FONTS-HELVETICA`](LICENSE-FONTS-HELVETICA)
exactly as U8g2's `LICENSE` gives it. The font data is not in this repository; it arrives
with the crate and ends up in whatever is built.

## If you pass a built program on

A built firmware image contains all of the above, and a built simulator the parts not marked
as the firmware's alone, so pass these on with it:

- [`LICENSE-MIT`](../LICENSE-MIT) and [`LICENSE-APACHE`](../LICENSE-APACHE) from the root,
  for this project's code and, the second, for Espressif's register values (Copyright 2026
  Espressif Systems (Shanghai) CO LTD; those are in the firmware image only);
- [`teetotum-LICENSE-MIT`](teetotum-LICENSE-MIT) and
  [`teetotum-LICENSE-APACHE`](teetotum-LICENSE-APACHE), for the code inherited from
  teetotum-rs/firmware (the firmware image only);
- [`crates/timer-ui/fonts/WixMadeforDisplay-OFL.txt`](../crates/timer-ui/fonts/WixMadeforDisplay-OFL.txt) and
  [`LICENSE-FONTS-HELVETICA`](LICENSE-FONTS-HELVETICA), for the two fonts.

The crates the build pulls from crates.io keep their own licences, all of them permissive
(MIT, Apache-2.0, BSD, Zlib and the like) when this was written; `cargo tree` lists them.
A crate's package does not always carry the licence text itself; where it does not, the text
is in that crate's repository at the same version. This project offers no built images.

## Fonts no longer used

Until 26 December 2026 the digits were Logisoso, from u8g2-fonts. It was replaced because
its licence is stated two ways at its source (OFL on U8g2's page, GPLv2 with the font
exception in the font's own file).
