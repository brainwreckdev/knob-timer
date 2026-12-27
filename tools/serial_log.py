#!/usr/bin/env python3
"""Record the board's log to a file, with a timestamp on every line.

    python3 tools/serial_log.py PORT out.log [--seconds 540] [--reset] [--all]

PORT is the board's serial port: `/dev/cu.usbmodem*` on macOS, `/dev/ttyACM*` on Linux.

Exists because `espflash monitor --non-interactive` printed nothing from the board when its
output went to a file (espflash 4.6.0, macOS), and a script or a coding agent cannot sit in
an interactive monitor. Needs pyserial (`pip install pyserial`, best inside a virtual
environment).

Opening the port resets the board on macOS, so a recording normally starts with the boot
log whether or not --reset is given. The port is held for as long as this runs: stop it
(`kill $(lsof -t PORT)`) before flashing. The USB link delivers lines in batches, so the
timestamps are good to about a second, not better.
"""
import argparse
import re
import time

import serial

# The second-stage bootloader's chatter, which is the same every time.
NOISE = re.compile(r"^(I \(\d+\) (boot|esp_image)|load:|mode:|SPIWP|entry |Build:|Saved PC)")

parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
parser.add_argument("port")
parser.add_argument("out")
parser.add_argument("--seconds", type=float, default=540)
parser.add_argument("--reset", action="store_true", help="pulse RTS to restart the application first")
parser.add_argument("--all", action="store_true", help="keep the bootloader's lines too")
args = parser.parse_args()


def open_port():
    port = serial.Serial(args.port, 115200, timeout=0.5)
    port.dtr = False  # GPIO0 released: boot the application, not the downloader
    port.rts = False
    return port


port = open_port()
if args.reset:
    port.rts = True
    time.sleep(0.2)
    port.rts = False

started = time.time()
pending = b""
with open(args.out, "w") as out:
    while time.time() - started < args.seconds:
        try:
            data = port.read(8192)
        except serial.SerialException as err:
            # The port goes away for a moment when the chip resets.
            out.write(f"[{time.time() - started:7.1f}s] serial error: {err}\n")
            out.flush()
            time.sleep(1)
            try:
                port.close()
                port = open_port()
            except serial.SerialException:
                pass
            continue
        pending += data
        while b"\n" in pending:
            line, pending = pending.split(b"\n", 1)
            text = re.sub(r"\x1b\[[0-9;]*m", "", line.decode("utf-8", "replace")).rstrip()
            if text and (args.all or not NOISE.match(text)):
                out.write(f"[{time.time() - started:7.1f}s] {text}\n")
                out.flush()
