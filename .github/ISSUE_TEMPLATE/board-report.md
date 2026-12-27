---
name: Report from a board
about: How the firmware behaves on your unit of the Waveshare ESP32-S3-Knob-Touch-LCD-1.8
---

**What you did and what happened**

**What you expected**

**The boot log** (the first lines after a reset: `PSRAM`, `Touch`, `Face`; `tools/serial_log.py` records it to a file)

```
```

**If it is about the knob:** a `knobscan` recording helps more than a description
(`cargo run --release --bin knobscan` from `firmware/`, turn a few clicks each way, paste the output).

**Firmware commit and how you built it** (toolchain version from `rustc +esp --version`)
