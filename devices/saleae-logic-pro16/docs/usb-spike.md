## A real capture without the app

The app's capture start is deterministic; the replay's is not. Start a capture in the app, kill
the app with `SIGKILL` so it cannot send a stop, and read `0x82` directly with libusb: the device
keeps streaming and returns a real 212,992-byte buffer. This is how the block shapes in
[PROTOCOL.md](PROTOCOL.md) were taken; one run gives one buffer.

# USB spike: watching the vendor app on macOS (2026-12-05)

This is the record of how the traffic in [PROTOCOL.md](PROTOCOL.md) was observed, so that it can
be repeated or extended. It is a tool note, not a protocol fact.

## Why a hook

We had no root on the machine (SIP on, no passwordless sudo), so DTrace's `usbtrace` and
`usbmon` were out, and the Saleae device is claimed by the vendor app while it runs. The
clean-room rule allows hooks that log what a program passes to its own USB library, so the app was
run with a small library inserted into it.

## Setup

1. Copy the app to a writable place, keep the original untouched.
2. Re-sign the copy ad hoc, keeping the app's own four entitlements (JIT, unsigned executable
   memory, executable page protection off, library validation off) and adding the one that lets
   dyld environment variables through; the copy otherwise keeps the app's behaviour.
3. Compile a dylib and launch the copy with
   `DYLD_INSERT_LIBRARIES=<the dylib>`. The library is loaded into the main process and
   the helpers.
4. The vendor app's graph server runs in the renderer helper process, so the dylib logs per pid
   into separate files; the USB calls come from the renderer.

The app ignores `DYLD_*` while `ELECTRON_RUN_AS_NODE=1` is set in the
environment (the harness sets it), so it must be removed when launching.

## What was hooked

The app's native library imports only `IOCreatePlugInInterfaceForService` from IOKit and
does its I/O through the IOKit user-client methods, so the library hooks both layers:

- `IOCreatePlugInInterfaceForService`, interposed with a `__DATA,__interpose`
  tuple (adding the symbol to the app would not work: it is a two-level-namespace reference). The
  real function comes from the tuple's `replacee` field, not from
  `dlsym(RTLD_NEXT)`: on this macOS, `dlsym` returns the interposer itself for
  a symbol that has an interpose tuple, which recurses.
- `IOServiceOpen`, `IOConnectMapMemory64` and the six
  `IOConnectCall*Method` entry points, to see which services were opened and which calls
  carried data.

The first version also patched the legacy `IOUSBLib` vtables; that turned out to be the
wrong layer for I/O (the app only uses `IOUSBLib` to read descriptors and uses the
user-client methods for everything else) and is not needed.

## What the arguments mean (inferred from the app's calls)

For the `IOUSBHostInterface` user client, the calls the app made were:

| Selector | Call | Arguments | Meaning as read |
|---|---|---|---|
| 2 | scalar, 0 in, 1 out | none | open, returns a value (ours differed per run) |
| 0 | scalar, 1 in | 0 | open/initialise |
| 5 | scalar, 1 in, 5 out | pipe 1..3 | pipe properties: direction, endpoint number, type, max packet size |
| 19 | async scalar | a mach port | register an async notification port |
| 10 | scalar, 2 in | 2, 1 | not known |
| 7 | scalar, 7 in | pipe, 0, 200, 200, buffer address, length, 1 | write to the pipe |
| 6 | scalar, 7 in, 1 out | pipe, 0, 200, 200, buffer address, length, 0 | read from the pipe |
| 6 | async method, 7 scalars | same shape | a queued read on the stream |

The first version of the tap confirmed the buffer shape with a call of our own: a write with the
five bytes "HELLO" reaches the transport as length 5 and that buffer, so the address in the fifth
scalar is the data buffer. (The device itself rejected the write, as it would any bytes that are
not its protocol.)

## What was not done

- No disassembly, decompilation or debugger of the app's code; only the arguments it passed to
  documented IOKit entry points were logged.
- No vendor file was copied into the repository; the logs stayed in /tmp and only the small
  facts in [PROTOCOL.md](PROTOCOL.md) and the descriptor fixture were kept.
- The vendor app was not modified in place; the copy was deleted afterwards.
