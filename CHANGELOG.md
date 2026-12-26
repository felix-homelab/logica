# Changelog

What changes for the people who use Logica, its MCP server or its command line. The format
follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). How entries are written is in
[RELEASING.md](RELEASING.md#changelog).

## [Unreleased]

### Changed

- **An analyser with Logica's firmware has a name on USB,** "Logica DLA-32 Plus" from "Logica", so
  that it can be told from other makers' devices with the same USB ID. Logica accepts these names,
  and still an analyser without one. Released versions find it too. Tested on the computer; not run
  on a device. (#342)

- **The app says before it installs Logica's DLA firmware that the threshold cannot be chosen yet.**
  It is set for 3.3 V logic; FNIRSI's firmware takes -5 V to +5 V. The line stands in the list of
  what is missing and in the firmware's guide. (#321)

- **An analyser with Logica's firmware can be updated from the app,** as one with FNIRSI's firmware
  behind Logica's bootloader could before. One whose FPGA design is missing or does not fit reads
  "Needs a firmware update"; one on USB 2 says that Logica's firmware captures on USB 3 only and what
  to do. `device.list` has a new field, `needsFirmware`, for the difference. Tested with a pretend
  analyser; not run on a device. (#315)

- **The serial number of an analyser with Logica's firmware is a number of ten digits,** no longer
  the 16 letters and digits of its chip's ID. Two analysers can share one, which is unlikely: about
  1 in 20,000 among 1,000 of them. An analyser that had the longer number counts once as a new
  device, in Logica and in Windows; the app's settings stay. Tested on the computer; not run on a
  device. (#312)

- **The sample rate list says how many channels a fast rate allows,** for example "1 GS/s (max 2
  channels)" instead of "(fewer channels)". (#304)

### Fixed

- **A capture that keeps only its newest part decodes the same after it is saved and opened again.**
  When it ends, its decoders and virtual analog channels now read the kept part from its beginning,
  as they do when the file is opened. So a packet that began in the dropped part is no longer shown,
  the first bytes after the cut can be misread until the line rests, and packets and problems are
  counted from the cut on. A signal that changed exactly at the cut was decoded upside down in the
  opened file and by decoders added later, which could leave nothing decoded. (#373)

- **A firmware update of the DLA no longer starts if Logica's bootloader 0.1.0 cannot finish it.** That
  version cannot write the FPGA's flash, and the analyser would have been left waiting in the
  bootloader. The app now says so before anything is written, and that version 0.1.1 is needed. (#368)

- **Our firmware for the DLA-32 Plus streams faster on USB 3.** It passes what the FPGA sends at 302 to
  307 MB/s instead of 217 to 268: the frames that had arrived were often not looked at when the
  computer had taken the ones before. (#359)

- **SPI with short or evenly spaced pauses is detected as SPI.** It was taken for JTAG on the clock and
  data lines, with the chip select as a UART or PWM line of its own, unless the pauses were very long.
  A range or live capture that begins or ends inside a frame is recognised too. (#352)

- **The first capture after a crash no longer fails.** When Logica was killed during a capture with
  its own firmware on the DLA, the next capture failed with "The USB read from endpoint 0x81 failed:
  endpoint stalled" if it began more than two seconds later, and only the one after it worked. The
  start of a capture now clears what the last one left behind. (#355)

- **A capture that waits for its trigger is no longer at risk from Logica's own command.** With Logica's
  firmware on the DLA the app speaks to the analyser while it waits, and a trigger at that very moment
  could break the USB link. The app now stops asking for samples first, and does it every 2.5 s
  instead of four times a second. That it loses no samples by it was measured on a DLA-32 Plus; the
  command before a trigger was tested against a simulated analyser only. (#347)

- **A capture configuration that names a channel twice is refused** with a message that names the
  channel. It was accepted before, and the capture then showed no edges on that channel. (#345)

- **A failed USB command to a DLA with Logica's firmware no longer stops the commands after it.** Only
  the stream's endpoint was started again after an error, so a later command could fail with
  "endpoint stalled" until the analyser was plugged in again. The error now also names the endpoint
  that failed. An analyser that answers nothing at all still has to be reset or plugged in again.
  (#339)

- **On Windows, the message about another installed driver no longer names FNIRSI,** so it also
  fits another maker's analyser. (#334)

- **Logica no longer takes another maker's analyser for a FNIRSI DLA.** Some have the same USB ID,
  for example the WeAct Studio Logic Analyzer V2; Logica opened whichever came first and sent it a
  request. It now reads the maker's name from the computer's list of USB devices and leaves such a
  device alone. The bench tools do the same, and refuse to choose when two devices can be the DLA.
  (#327)

- **A DLA with Logica's firmware on USB 2 answers the computer's requests also after a short pause.**
  A request that came while the firmware was busy for some milliseconds could go unanswered until
  the computer gave it up. That is the likely reason why an analyser answered only 15 to 20 s after
  a firmware installation; it is read from the code, not measured. Tested on the computer; not run
  on a device. (#314)

- **A device whose driver stops unexpectedly during a capture can be used again without restarting
  Logica.** It stayed busy, and an output switched on then was shown as on although nothing reached
  the device. It now counts as disconnected, says why, and connecting it opens it anew. What was
  captured is kept; its outputs are not reported as off, because that is not known. (#318)

- **A firmware update of a DLA is refused when the memory with its FPGA design seems to sleep.** It
  then reads as empty and takes no write, and the update used to stop halfway, with the analyser
  waiting for firmware. Logica now writes nothing and says to unplug the analyser and try again.
  An update that is refused before anything was written also starts the analyser's firmware again.
  Tested against the bootloader's simulator; not run on a device. (#308)

- **A command no longer breaks a fast capture with Logica's DLA firmware,** and a program that is
  held up for more than 5 s while its capture waits for a trigger keeps the capture when no output
  is on. The first rests on a reading of the bench's logs, not on a measurement. Tested on the
  computer; not run on a device. (#301)

- **A DLA output is not listed as on after the computer slept.** Logica's firmware switches the
  outputs off then; Logica now asks the design again, shows them as off, says why, and leaves
  switching them on to you. Tested against the fake firmware; no output has been switched on a
  device. (#290)

- **A DLA capture that ended because Logica was held up or the computer slept says so,** with
  Logica's firmware, instead of blaming the capture design. Tested against the fake firmware; not
  run on a device. (#302)

### Added

- **Logica's DLA firmware keeps the first failure of its USB 3 link** and gives it to the bench
  program over the control endpoint, which can work when the analyser answers no command.
  `dla_fw usb3 failure` says in words what the firmware and the USB block each believed at that
  moment. Read it after a stream or after a reset over USB, not beside a stream. Five behaviours can
  be switched on for comparing them; none is by default. Tested on the
  computer; not run on a device. (#341)

- **Logica offers its own firmware for the DLA-32 Plus when a build carries it.** The analyser panel
  names the version, and the update dialog says what it replaces, what is missing in it, how long it
  may take and how to go back to FNIRSI's. It never starts by itself, and an offer can be dismissed.
  No build carries firmware yet, and the app says so: writing the FPGA's flash has not been tried
  on a device. "Choose a file…" also takes `.fw` packages. Tested with a pretend analyser. (#316)

- **An analyser with Logica's firmware is back on USB 3 after the computer slept.** A computer that
  wakes often finds it on USB 2, where it cannot capture; the firmware then looks for USB 3 once
  more by itself, before any program uses it. Plugged into a port that only does USB 2 it does not
  switch. Tested on the computer; not run on a device. (#295)

- **An analyser with Logica's firmware says why it cannot capture.** The device list tells whether
  its FPGA design is still starting, does not answer, does not fit the firmware or answers with
  something else, and why it is on USB 2: no USB 3 computer, a link that did not hold, or a
  command. The firmware restarts a silent design once by itself. It no longer switches outputs off
  under a running capture stream without ending the stream first. Tested on the computer; not run
  on a device. (#293)

- **An analyser with Logica's firmware comes up on USB 3 by itself** when it is plugged in, and on
  USB 2 when the port, the cable or the hub does not do USB 3. A lost USB 3 link is tried again
  first. If a computer cannot set the analyser up on either for a minute, it waits in Logica's
  bootloader, so it can be updated without opening the case. Before a restart the firmware also
  wakes the flash that holds the FPGA's design, so the bootloader can write it after a design was
  loaded over USB. Tested on the computer; not run on a device. (#289)

- **The DLA's four PWM outputs can be set with Logica's firmware,** between captures, with a capture
  design that has them. The device list shows the frequency and duty the output really has, an
  output counts as off only when the design says so, and they are switched off when the analyser is
  opened or closed and after an error. Tested against the fake firmware and design; no output has
  been switched on a device. (#287)

- **The DLA driver names the lanes in use.** With a capture design that takes them, a capture of,
  say, 3 channels on 4 lanes is sent the spare lane as 0, so a busy input nobody asked for no longer
  fills the stream. A trigger table still sees every input. Tested against the fake firmware; not
  run on a device. (#286)

- **The DLA's firmware has a version of its own, 0.1.0 at its first release.** An analyser with
  Logica's firmware says "Logica 0.1.0" whatever the app's version is. Analysers from the bench
  still say 0.2.0, which does not make them newer. (#284)

- **Logica's firmware switches the outputs off when the computer goes away,** and sets the
  analyser's status light: ready, on USB 2 or fault. Outputs go off when the connection or the
  program is gone for 5 s, and before a restart. Only for a capture design that takes these
  settings. Tested on the computer; not run on a device. (#283)

- **The fast capture design can leave out inputs nobody asked for.** Three channels take four lanes,
  and until now a busy input on the spare one filled the stream. A start can name the lanes in use;
  the design sends the others as 0, so they cost nothing, while the trigger still sees every input.
  Nothing in Logica names them yet, and without that captures are as before. Simulated and built,
  not run on a device. (#280)

- **The first release's capture design shows what the analyser does on its status light.** Orange:
  just started; purple: capturing; blue, blinking: waiting for the trigger; red for a third of a
  second: samples were dropped. Ready (white), on USB 2 (yellow), fault (red) and off come from the
  firmware, which does not say them yet, so until then the light is orange between captures.
  Simulated and built, not run on a device. (#278)

- **The first release's capture design has the four signal outputs.** An outputs frame sets each of
  them from 1 Hz to 20 MHz in steps of 5 ns, and the design's report says so. They are off after
  load, and starts, stops and triggers leave them as they are. The design does not switch them off
  when the host goes away; that will be the firmware's work. Nothing in Logica sends the frame yet,
  so no output runs. Simulated and built, not run on a device. (#272)

- **Each analyser with Logica's firmware has a serial number of its own,** read from an ID in its
  chip, so it is recognised on any USB port. The window shows it; the device id and MCP answers
  do not carry the number, and copied text leaves it out. After a firmware update the analyser is
  found again by its USB port, never as "the first one". Tested on the computer; the ID has not
  been read on a device yet. (#271)

- **The DLA driver can wait for a trigger of up to 16 levels.** With the first release's capture
  design it offers 16 levels, each counting up to 255, with conditions on any of the 32 inputs,
  captured or not, also at 1 GS/s with 1 or 2 channels. The capture begins 32 samples before the
  trigger, and one that ends without it says which level it waited for. A design that does not
  take the trigger gives an error and no capture. Tested against the fake firmware; not run on a
  device. (#269)

- **The fast capture design has its status light as a part, not in a build yet.** The analyser's
  firmware can say ready (white), on USB 2 (yellow), fault (red) or off; over that the design shows
  that it captures (purple), waits for the trigger (blue, blinking) or dropped samples (red for a
  third of a second). Until the firmware says something it is orange. Every build still blinks
  blue and glows green while it sends. Simulated, not run on a device. (#270)

- **The fast capture design has its four signal outputs as a part, not in a build yet.** They make
  square waves from 1 Hz to 20 MHz with any high time in steps of 5 ns, are off after load, and only
  an outputs frame that is right as a whole switches one on or off. Changing one leaves the others
  running. Every build still holds the four pins low. Simulated and placed, not run on a
  device. (#266)

- **The fast capture design says which settings are in force.** Its report is followed by status
  words, in which the number the host gave its last start comes back, so that a host can tell
  whether a start arrived. It checks frames with a trigger table, output settings or the status
  light's state as a whole, and refuses and counts them until it has those parts. A damaged or
  unknown frame changes nothing. The driver does not use this yet. Simulated and built, not run on
  a device. (#261)

- **The fast capture design's packer can begin a block at the trigger's sample.** The block in work
  goes out first, and the new one carries the mark the block layout already has for it. Nothing uses
  it yet: the design has no trigger. The packer's slowest paths are shorter too, which gives the
  first release's build about twice the timing reserve on its sample clock. What it sends is
  unchanged. Simulated and built, not run on a device. (#247)

- **The DLA driver offers only the rates a capture design's report lists.** The first release's
  design lists the stock analyser's 15 stream rates, so with it 62.5 MS/s is not offered and 32
  channels stop at 50 MS/s. A design that lists no rates is offered the driver's own list, as
  before. Tested against the protocol crate and the fake firmware; not run on a device. (#252)

- **The fast capture design has the build the first release will use.** On the DLA-32 Plus it
  reports the stock analyser's stream rates and no more: 1 and 2 channels at 1 GS/s, 4 at
  500 MS/s, 8 at 250 MS/s, 16 at 125 MS/s and 32 at 50 MS/s, and the stock's lower rates. It packs
  every capture and sends it through the analyser's 512 MB of memory, so at these rates a USB
  link that takes nothing for 2 seconds costs no sample, whatever the signal; after that every
  drop is said. Simulated and built, not run on a device. (#245)

- **The DLA driver offers 4 and 40 MS/s, the two rates of the stock analyser that were missing.**
  4 MS/s is offered with every capture design; 40 MS/s only with a design that reports its rates,
  as it is no whole number of the older designs' 100 MHz clock. Tested against the fake firmware;
  not run on a device. (#249)

- **The fast capture design packs every capture, so each width samples twice as fast.** On the
  DLA-32 Plus 4 channels reach 1 GS/s, 8 reach 500 MS/s, 16 reach 250 MS/s and 32 reach
  125 MS/s. These rates are gap-free only while the signal changes seldom enough to pack. On the
  bench that was about 64 million changes a second. A busier signal drops whole blocks once the
  analyser's memory is full. The design says every drop, and the driver then explains in a note
  that the rate is above the mode's plain top. Inputs that stand still cost about 1 MB/s. The
  design's report lists these rates in a field that older versions of Logica skip. The design is
  loaded from the bench; its report has been read on a device, no capture through the driver
  has run on it. (#234)

- **The fast capture design samples every width at lower rates too, down to 1 MS/s.** 4, 8, 16
  and 32 channels take any rate of 1 GS/s divided by a whole number up to 500, 250, 125 and
  62.5 MS/s, and the design's report says so: on the DLA-32 Plus the rate list then offers
  200, 100, 50, 25, 20, 10, 5, 2 and 1 MS/s beside the top rates. A rate under 1 MS/s says it
  is the slowest. The design is loaded from the bench, and its report has
  been read on a device. (#232)

- **The DLA driver captures 1 and 2 channels at 1 GS/s from the fast design's folded blocks.**
  When the design's report says it folds, 1 GS/s is offered for up to 2 channels. The start asks
  for the fold and the channels' lanes, and the driver puts every sample time on its channel in
  time order, so the capture's sample numbers and rate are those of the 1 GS/s signal. Dropped
  samples and lost blocks are placed at the right sample. A folded capture cannot wait for a
  trigger, and the driver says so. The host's intake takes 2.4 GS/s (2 channels) and 4.1 GS/s
  (1 channel) of a busy signal in the benchmark. Tested against the fake firmware and a fuzz test;
  not run on a device. (#231)

- **A capture on a design that reports its modes is tested in every width, and a rate that does
  not fit the channels says how many channels do.** With a report of 4, 8, 16 and 32 lanes the
  driver is tested against the fake firmware: the start word and lane map for inputs chosen from
  anywhere, every sample on its own channel, and a dropped block as a gap with its place. "500 MS/s
  is not available with 20 channels" now adds "Use 16 channels or fewer for that rate, or lower
  the rate", for every device. The window needs no change: its rate list already follows the
  channel count. Not run on a device. (#228)

- **Logica's DLA firmware can ask the capture design what it offers, and its relay arms the next
  burst at once.** The driver asks the design for its report when the analyser is opened and
  offers what it reports; firmware that cannot, and designs that do not answer, keep today's
  fixed capabilities. The relay's short path does not raise its rate: on one DLA-32 Plus it
  passes 268 MB/s at most, as before. (#227)

- **The window says when a capture nears the end of memory or disk, and can keep only the newest
  part.** The capture guard's warning and its end of a capture appear as notices with the reason.
  A Stream capture until stopped has "Keep only the newest part" with the seconds to keep, so it
  can run for days. (#199)

- **A capture until stopped can keep only its newest part.** `capture.start` takes
  `keep: { seconds?, megabytes? }`; the oldest samples are then dropped while it runs, with what
  the decoders found in them, and its working file gives the space back, so it can run for days
  without filling memory or disk. Sample numbers still count from the capture's start; the
  summary's `firstSample`, and the saved file, say where the kept part begins. Older releases
  open such a file and show the dropped part as a flat line. (#198)

- **A live capture is warned of, then ended, before memory or disk run out.** While a capture
  runs, Logica watches the memory its data takes and the free space on the disk with the working
  folder. It warns once (at half of the machine's memory, or below 10 GB free) with the time left
  at the current rate, and ends the capture before the end (three quarters of memory, or 5 GB
  free), keeping everything that arrived so it can be saved. Such a capture says which limit it
  reached in its summary, in `capture.done` and in its saved file, apart from a failure or a stop.
  MCP clients get a `capture.limit` event and an updated summary. (#196)

- **An analyser that runs Logica's own firmware carries a badge.** The start screen and the
  analyser panel show "Logica 0.1.0", the firmware's version, next to the model, with a tooltip that says what it
  means, and "About this analyser" says whose firmware it is. An analyser on FNIRSI's own
  firmware has no badge. (#191, #298)

- **A long, mostly quiet capture is saved as a small file.** A `.lacap` file now holds a run of
  quiet stretches as one record, so its size follows the activity in a capture, not its length:
  2^50 samples on two channels with a few edges take about 3 kB instead of 5 GiB. Such a file is
  `.lacap` format 1.1; releases before this one cannot open it and say it is damaged. Captures
  where this would save less than about 1 MB, which is nearly all of them, are still written as
  format 1.0 and open everywhere. Files of format 1.0 open as before. (#176)

- **A capture that ended in failure says why, apart from one you stopped.** The capture's
  summary, its saved file and the `capture.done` event carry an optional `failure` with the
  reason; it is absent for a stop, for an end at a memory or disk limit and for a complete
  capture. MCP summaries and the window show it, and the data that arrived is kept. The state is
  still `aborted`. A file saved before this existed says nothing either way. (#170, #309)

- **An analyser that runs Logica's own experimental firmware is listed.** That firmware cannot
  capture yet. The list now shows such an FNIRSI DLA with its model and the firmware's
  version and says why it cannot capture, instead of showing nothing; "Update firmware…"
  writes FNIRSI's firmware to it again. (#63)
- **Logica's experimental firmware loads an FPGA design over USB without writing the flash.**
  A bench command for the maintainer (`dla_fw load`), not something the app offers: the
  analyser's own design is back after unplugging. (#67)
- **An FNIRSI DLA with Logica's experimental firmware captures on USB 3.** With Logica's
  capture design in its FPGA, loaded from the bench, it is listed with its channels and
  captures in Stream: 100 MHz divided by a whole number, up to 32 channels, one trigger level.
  On USB 2 the list says why it cannot capture. (#107)
- **It loses far fewer samples to a busy computer.** The blocks are checked and decoded
  about three times faster: on a DLA-32 Plus, 50 MS/s of 32 channels that change often now
  arrive without a drop. (#109)
- **A capture no longer drops samples at its start, and a drop says where it was.** The
  computer's reads wait before the analyser starts sending, and the note on dropped samples
  says how far into the capture the first one was. (#113)

- **A capture goes on after a block that cannot be read.** A transfer that comes back short,
  garbage in the stream or a damaged block no longer ends a capture on a DLA with Logica's
  firmware: the reader finds the next block, the lost samples show as a gap, and a note says
  how many, where, which blocks and how many bytes were passed over. It gives up only after
  1 MiB in a row that is no block. (#169)

- **A capture whose first block is lost keeps its start and its trigger.** On a DLA with
  Logica's firmware, the capture begins at sample 0 without a trigger and, with one, at the
  trigger's block less the samples asked for before it, so the lost samples are a gap at their
  place and the trigger position and the count of dropped samples are right. If the first
  block and the trigger's block are both lost, the capture says its start is not known
  instead of guessing. (#172)

### Changed

- **An analyser in Logica's bootloader is listed by its model,** DLA-32 Plus or DLA-16 Plus, and
  the update dialog names it. An analyser whose factory settings hold neither gets no firmware,
  with the reason, rather than a guess. Tested against the bootloader's simulator, not on a device.
  (#291)

- **A busy Mac loses less of a DLA stream.** On macOS the driver keeps 256 reads of the stream
  waiting instead of 32. On a DLA-32 Plus, measured with the bench tool while the computer was
  busy, the analyser's link then carried 231 to 242 MB/s where it had carried 181 to 207. That
  is still short of the 256 MB/s that a busy signal needs on 2 to 16 channels at their top
  rates. Windows and Linux are as before. (#259)

- **The fast capture design chooses its samples in one place for every channel count.** The blocks
  it sends are the same, byte for byte, at every rate and width; the design takes about 1,200
  fewer of the FPGA's 17,500 logic cells, which makes room for the trigger. That trigger will
  look at the same samples the capture keeps, on all 32 inputs. The design is loaded from the
  bench. (#243)

- **Capturing 4 and 8 channels from our own analyser takes more than twice the rate on the
  host's side.** A busy block of the stream now goes to the capture as the bits of each channel
  that changes in it, many samples a step, instead of as an edge at a time: the engine takes
  800 to 1,500 MS/s of 4 and 8 channels (busy, or the test pattern) instead of 340 to 500, which
  is 1 GS/s on 4 channels and 500 MS/s on 8 with room to spare. The captured data is the same;
  16 and 32 channels are as before. (#221)

- **The capture store takes level changes nearly twice as fast.** A busy line costs 2.8 ns an
  edge in the store instead of 4 to 7 ns, so the engine takes 330 to 520 MS/s of the analyser's
  stream on the host's side instead of 130 to 230. (#220)

- **Capturing with our own analyser no longer depends on one host core.** The stream is framed,
  decoded and turned into edges on three threads beside the one that reads the link, so the
  host's intake takes 390 to 640 MS/s on every width instead of about 130; a capture that
  fails or is stopped ends every thread and says why as before. (#219)

- **A long live capture takes a quarter of the memory it took.** The coarse level of detail of
  each chunk, most of what a capture held in memory per chunk with an edge, now stays in the
  chunk cache and the working file like the samples: at 32 channels and 100 MS/s with every
  channel busy, memory grows 0.14 GB an hour instead of 0.54 GB. (#201)

- **The window offers no sample rate below 50 MS/s.** The analyser panel, the start screen and
  "About this analyser" list rates from 50 MS/s up; a Stream starts at the lowest of them the
  connection keeps up with, and "Until I stop it" on an FNIRSI DLA now runs 6 h 6 min at most
  instead of days. A rate remembered from before becomes 50 MS/s without an error. The engine,
  MCP and the command line still offer every rate, and a device with nothing that fast keeps
  its own rates. (#190)

- **A VCD file with a timestamp far beyond the rest opens as a long quiet stretch.** Only a
  span past 2^53 samples is refused, and the message names the timestamp; below that the
  stretch costs neither memory nor file space. (#177)
- **On macOS, a capture from an FNIRSI DLA with Logica's experimental firmware arrives about
  a fifth faster.** The driver reads the stream one burst at a time: on a DLA-32 Plus
  242 MB/s reach the computer instead of 197, which is 97 MS/s of 32 channels that change
  with every sample. Other systems read as before. (#129)
- **On macOS, the stream from an FNIRSI DLA with Logica's experimental firmware keeps more
  room to spare.** The driver keeps 32 reads waiting instead of 16: on a DLA-32 Plus the
  firmware's test stream reaches the computer at 296 MiB/s instead of 284, and keeps its
  fastest rate when every processor core is busy. Other systems read as before. (#180)
- **Logica's experimental firmware for the FNIRSI DLA passes a whole capture at 100 MS/s on
  to the computer.** The firmware is now built for speed instead of for size: on a DLA-32
  Plus 250 MB/s reach a MacBook instead of 226 to 245, which is every sample of 32 channels
  that change with each one. (#132)
- **A long capture on quiet lines needs far less memory.** A stretch without a change is held
  as one entry however long it is, instead of one entry for every 16.8 M samples: memory now
  follows how much the lines change, not how long the capture runs. (#168)
- **A capture can run for about 104 days at 1 GS/s instead of 4.9 hours.** The limit is now
  2^53 samples, the most the window can show exactly; saving and opening no longer need memory
  for the length of a capture. (#171)

### Removed

- **The Saleae Logic Pro 16 is no longer listed.** Its driver was never finished: the analyser
  was shown as "In progress" and could not capture. The driver and its documents are gone.
  (#88)

### Fixed

- **A capture that could not start says so.** `capture.start` with `wait` returned success with no
  capture when the device failed before its first data, for example because it was busy with
  another capture; a client had to notice the missing capture and got no reason. It now fails
  with the device's reason ("The capture did not start on …"). `wait: false` is unchanged: the
  window and the event stream report the failure as before. The MCP `capture` tool fails too,
  and says that nothing was recorded, instead of reporting "Captured". (#281)

- **The decoded table no longer shows frames twice or skips some** when a decoder decodes again
  while a next page is being read, and it stays as long as it was instead of going back to its
  first 200 frames (up to 1,000). (#292)

- **A capture stopped right after its start ends in the design too.** A stop that came while the
  capture design was still emptying its memory for the new capture was forgotten: the design
  captured on and refused the next trigger. Simulated and built, not run on a device. (#285)

- **A stop of a capture with Logica's firmware is no longer lost while data comes in.** A block
  from the FPGA could overwrite the mark of the frame the firmware was sending, and the design
  then kept capturing, so the next capture's trigger was refused. The firmware sends such a
  frame again. Tested against a stand-in for the link; not tried on the analyser. (#282)

- **The DLA driver copes with old answers from the capture design.** With today's firmware the
  answer to a question often belongs to an earlier one, so a design could look as if it had no
  report or had refused a trigger. The driver now asks again, a few times, and sends a refused
  trigger once more after a stop. When no report comes at all it says so and refuses a capture
  with a trigger, instead of capturing without waiting. Tested against the fake firmware; not run
  on a device. (#277)


- **A capture with Logica's firmware waits for its trigger as long as it takes.** The firmware
  ended the stream when nothing had come for two seconds, and the capture failed. It now gives a
  stream up only when the computer stops taking what is there, and then halts it, so that the
  program learns of it. A capture left waiting by a program that ended is stopped when the next
  program sends its first command. Not tried on the analyser. (#274)

- **Logica's firmware gives the capture design's answer to the question just asked.** After a
  capture the design still had a credit and answered early, and the firmware then read the other
  receive buffer: an old report, or old settings. A capture with a trigger was refused, or ran
  without waiting. Tested against a stand-in for the link; not tried on the analyser. (#276)
- **A firmware update of the DLA that stops never starts new firmware with the old FPGA image.**
  The app wrote the MCU application and recorded it before it replaced the FPGA image, so a power
  cut at that moment could leave a pair that does not fit. It now writes the FPGA image first and
  records both at the end: a stopped update starts the old firmware, the new one or the
  bootloader, and can be run again. FNIRSI's firmware put back after Logica's also no longer keeps
  the watchdog setting of Logica's, which could have reset it at every start. The bootloader is
  unchanged. Tested on the simulated flash; no update was cut off on a device. (#251)

- **A capture design without a trigger no longer offers one.** The DLA driver offered one trigger
  level for every design that reported itself, also the fast design, which has none: the capture
  started at once and only said that the trigger did not fire. It now offers a trigger only where
  the design's report gives a window for it, and says that there is no hardware trigger
  otherwise. Tested against the fake firmware; not run on a device. (#248)

- **`dla_fw usb3 stay` says rightly when the analyser leaves USB 3.** Its help said after 10 s
  without a command; the firmware only goes back when no first command came within 10 s, and
  otherwise stays however long the host is quiet. The help now also says that an unplugged
  analyser starts again on USB 2 with the FPGA's image from the flash. (#237)

- **An analyser with Logica's firmware but no capture design is no longer shown as waiting for
  firmware.** The window says "Needs a capture design", explains that its firmware needs no update
  and what is missing (a design in the FPGA, and USB 3), and offers no firmware update; only an
  analyser in its bootloader still waits for firmware. (#236)

- **A live capture from the analyser is taken in at the stream's rate, not a fifth of it.** The
  queue between the analyser's thread and the engine held 256 messages, a few milliseconds of a
  fast stream, so the analyser's reads waited for the engine's next poll and a 100 MS/s capture
  on 32 channels arrived at 18 MS/s. It now holds up to 64 MiB, and the same capture is taken in
  at the speed of the engine's store. (#211)

- **A capture that keeps only its newest part is summarised, searched and exported over what it
  kept.** `summarize` on such a capture, live or opened again, started at sample 0 and said
  every channel never changes level. It, and every other command with an optional range
  (measurements, search, decoded frames, virtual analog values and their CSV, the picture), now
  starts where the kept part does; a range that ends in the dropped part is refused with the
  reason, and one that starts there is cut and says so. `logica inspect` shows where the kept
  part begins. (#204)

- **`logica inspect` says that the capture guard ended a capture, and why.** A saved capture
  that ran into the memory or disk limit showed the limit only as a warning note in the readable
  form; it now has a line of its own (as `inspect --json` always had it in `limit`), and a
  capture that failed says why on a line of its own. (#207)

- **The capture guard's message names small sizes in the unit that fits.** A limit of a few
  megabytes read "0.0 GB"; it now reads "3.0 MB". (#207)

- **A command on a capture that was started without waiting and has no data yet says so.** It
  used to answer "There is no capture"; it now says the capture has started and joins the
  session when the device delivers its first data. (#207)

- **"Until I stop it" on an analyser with Logica's experimental firmware runs on past about
  4.9 hours.** The firmware's relay now runs until Logica stops it, where it used to end after
  2^32 packets (about 4.9 hours at 100 MS/s on 32 channels). The firmware says that it can, and
  Logica asks for it only then: with the firmware installed before, a capture still ends at
  that count and says why. The bench probe shows which relay a firmware has. (#194)

- **A capture that fills the disk ends with its data kept and can be saved.** When the working
  file could no longer grow, chunks were lost, the capture stayed unfinished, detection and
  measurements failed and saving left an empty file. Now nothing that arrived is lost, the
  capture ends `aborted` with the reason, analysis works on what was kept, and it saves to another
  disk. (#193)

- **"Until I stop it" on an analyser with Logica's firmware no longer ends after 3 hours at
  100 MS/s.** The 2^40 samples limit belongs to the stock FNIRSI protocol; our own path now
  reports the capture store's ceiling (2^53 samples, about 2.9 years at 100 MS/s) and the window
  says nothing of a limit there, nor asks any device without one for a day. A soak's block
  counters no longer wrap at 2^32. Fixes #185. (#187)

- **A capture says why it ended when a sample count ended it.** An info note names the number of
  samples asked for, or the ceiling that was reached; on Logica's firmware a warning also says
  when the relay's 2^32 packets were all sent before the capture was complete. (#187)

- **A live capture through the MCP server keeps up with the analyser.** While a capture runs,
  the server now takes in its data every 2 ms instead of every 50 ms. A DLA-32 Plus at
  100 MS/s on 32 channels used to arrive at under 1 MS/s with the engine nearly idle, its
  memory filling, and longer captures dropped samples; now it arrives at about 15 MS/s.
  (#184)
- **A custom pulse-code protocol that repeats a check reports each problem once.** A frame
  that fails a check listed in a config several times used to say the same sentence once per
  copy; it now says it once. (#165)
- **Logica's experimental firmware refuses a stream whose packet count would wrap its 32-bit
  counters.** A stream test of more than 4,294,967,295 packets in all is answered with
  "malformed" instead of ending early or waiting for packets that never come; the host's own
  requests are far below it. Takes effect once the firmware is installed. (#161)
- **A capture with Logica's own analyser design that fails to start switches the link to the
  design off again, and one that fails on a damaged block keeps the samples before it.** A
  start the analyser refused or did not answer used to leave its link to the FPGA switched on,
  and the samples read ahead of a damaged or cut-short block were dropped with the error. A
  command that cannot be sent now says why (unplugged, not taken) and no longer "no answer".
  (#159)
- **MCP over HTTP answers a bad request with what was wrong.** A body that is not JSON, nests JSON
  too deep, is not a JSON-RPC message, is over 4 MiB, or has the wrong content type is refused with
  a sentence saying what to change, as over stdio, and the server keeps answering. (#160)

- **A decoder given a role it does not have says so.** Adding a decoder with a role name it does not
  have (for example `rx` for UART, whose role is `data`) now names that role and lists the ones
  the decoder has, instead of asking for a channel for the data line. (#157)

- **A damaged block from Logica's own analyser design is named by its place.** The capture's
  error says which block that came from the analyser could not be read, and a block whose
  samples would run past the last possible index is refused with a reason instead of crashing
  the reader. (#152)
- **`logica convert` no longer leaves a half-written output or replaces a good one when it fails,
  and `logica <command> --help` prints the help.** A folder given as a file is named as a folder.
  (#151)
- **An agent that sends bad input gets an answer that says what to change.** A line that was not
  JSON, JSON nested too deep, or a `tools/call` without a tool name used to get no answer or only
  "method not found"; each now gets an error with the request's id and a sentence. A command's
  input that is wrong names the field (`` `roles.data` is wrong ``), a wrong `action` says what
  was given, and an error no longer repeats a 100,000-character id in full. A cursor of 2^64-1
  in `get_decoded` is an empty page, and subscribing to the same resource again changes
  nothing. The undo history keeps the latest 10,000 entries instead of growing for ever. (#148)
- **UART, DMX512 and CAN decoders no longer stall on a capture longer than 2^53 samples.**
  Past that, the decoder read the same start bit again and again and filled the memory with
  frames. A PWM measurement near the end of that range no longer takes a working signal for
  a stopped one. (#147)
- **A protocol of your own that contradicts itself is refused with the reason.** A word or
  field of more than 64 bits (it overflowed while decoding), a bit count whose least is above
  its most, a 0 and a 1 with the same timing, a checksum that sums itself, byte labels that are
  not byte values, lists of thousands of frames or fields, and a preset that sets something its
  base decoder does not have, or a value it does not accept, or whose base has no decoder of its
  own. (#147)
- **A capture with a far-off sample is refused with a reason instead of using gigabytes.** The capture store holds at most 2^44 samples (4.9 hours at 1 GHz). A file or device that places a sample beyond that, for example a timestamp far too large, now fails with "too long to hold" instead of allocating a summary for every empty stretch. (#145)
- **A damaged VCD file is refused at once instead of filling the memory.** A `$var` that claims
  billions of bits, or a timestamp far beyond the rest of the file, made the import run for
  minutes and ask for gigabytes; it now says why it cannot read the file. (#140)
- **A design load refused on USB 3 says why.** The analyser's own firmware refuses a load
  while it is on USB 3; the program called that an unknown argument. It now says that loading
  a design works on USB 2 only, and names the other refusals (nothing tried yet, flash, HSPI)
  the same way. (#137)
- **Undo and redo bring back exactly what was.** Redo after several undos goes forward in
  order; undoing an agent's view change on a capture from a device, a marker that moved the
  view, an agent bringing a tab to the front or opening a file brings the view and the tab in
  front back; a virtual analog channel whose decoder or input channel was removed, and a
  decoder that no longer fits the one it reads, come back with undo; renaming a channel or a
  decoder renames it in what decoders decoded; undo no longer stops at a change to a capture
  that was closed. A device command that fails no longer keeps the
  device's lease, and a blank title on opening or capturing means the default one. (#142)

## [0.2.0] - 2026-12-13

### Added

- **Firmware update for an analyser that waits in Logica's bootloader.** An FNIRSI DLA with
  Logica's experimental bootloader and no firmware is now listed, with the reason it cannot
  capture, and "Update firmware…" writes FNIRSI's firmware file to it: the dialog shows what the
  file holds and what will be written, then a progress bar, then how it ended. Only what the
  analyser does not hold already is written, and every write is checked. Only the person in the
  app can do this; agents are refused (commands `firmware.inspect` and `firmware.update`,
  safety class `firmware`). A working analyser with that bootloader is updated the same way from
  "Update firmware…" in the analyser panel, and the bootloader itself can be replaced by a newer
  one. (#40)

- Window: a decoder that reads another decoder is added from that decoder. Its inspector has
  "Decoders on this one": what its data reads as (an SPI flash, an I²C EEPROM) is chosen already
  and says why it was found, and "Decoders" in the toolbar lists the same finds. Protocol lists
  are found by typing a part of the name, the group or a name the protocol is also known by.
  (#26)
- Stacked decoders are suggested: a decoder says which stacked protocols its data reads as, and
  why (flash commands in SPI transfers; a device answering at 0x50 to 0x57 on I²C, with the
  memory size read off the length of its address). Through MCP the `decoder` tool says it when
  a decoder is added; the command `decoder.stacks` lists every stacked protocol that can read a
  decoder, found or not, with the reason. Nothing is added without being asked. (#25)
- **I²C EEPROM**, a stacked decoder on an I²C decoder: what is written to and read from a
  24-series EEPROM with the memory address of every byte, the address carried over from earlier
  transfers, for chips with one or two address bytes. An EEPROM that does not answer while it
  stores a write is shown as busy, with how long that took; with the page size given, a write
  that wraps at the end of a page is marked. Through MCP and the command API: `decoder.add`
  with `protocol: "i2c-eeprom"` and `input`, the I²C decoder's id. (#20)
- Window: a decoder that reads another decoder (SPI flash, I²C EEPROM) is drawn in the group of
  the decoder it reads ("SPI + SPI flash"), its inspector leads to that decoder, and a decoder
  that is read says by which one and cannot be removed before it. (#22)
- Decoders on decoders: a stacked decoder reads a decoder you already have instead of channels,
  follows it when its settings change and while a capture runs, and is saved with the capture.
  The first one is **SPI flash**, on an SPI decoder: every command of a serial NOR flash by name,
  its address, the data read or programmed with the memory address of each byte, the status
  bits, and the maker and size from the JEDEC ID. A program or erase without write enable, a
  command cut short and data on four lines are marked and say why. Through MCP and the command
  API: `decoder.add` with `protocol: "spi-flash"` and `input`, the SPI decoder's id. (#19)
- Window: a setting, "A new capture", for what a capture you start does with the capture in
  front: it opens in a new tab, as before, or it replaces the one in front. Replacing closes
  only a finished capture from an analyser that was never saved; saved captures and opened
  files stay open. (#15)
- Window: a capture started while the Start screen is in front comes to the front, instead of
  running behind it. (#15)
- Window: the middle mouse button closes a capture's tab, and a tab's tooltip shows the file's
  path. The start screen becomes one column in a narrow window. (#15)

### Changed

- Window: the settings open as a dialog in the window instead of a window of their own. (#15)
- Window: the rail with the panel buttons is at the right edge of the window, and every panel
  opens next to it; a narrow strip frames the capture at the left edge. Channels, Markers, Search and
  Measurements are opened from the rail too, while a capture is in front, and the inspector
  they open in shares its place with the analyser and activity panels: opening one closes the
  other. The toolbar above the waveform keeps zoom, "Decoders"
  and "Measure a stretch". The settings button has a gear as its icon. (#15)
- Searching for pulses or edges on a busy channel is much faster: a search over 22 million
  edges takes a tenth of a second instead of three. Decoding PWM, summarising a capture and
  taking in packed samples (`.sr` files, analysers that send them) are two to four times
  faster. (#17)

### Fixed

- FNIRSI DLA: a Buffer capture no longer begins with the capture before it. The filler the
  analyser sends after a short capture arrives about a second later, after the driver had stopped
  reading, and the next capture read it as its first samples. The driver now reads the filler when
  it lets go of the analyser, and the stop's drain decides whether it is still due. (#44)
- FNIRSI DLA: the firmware version shown is the analyser's own (1.1 for the current vendor
  firmware), read from its version reply. What was shown before, 1.3.32, was not a version: its
  middle number followed the USB link, so the same analyser showed 1.2.32 on a USB 2 cable. (#33)
- Window: the waveform has the width of its place from its first frame. It was drawn 800 pixels
  wide for a moment after a capture opened, and a click in that moment landed on another time
  than the one under the pointer. (#29)
- Window: the keyboard map (F1) shows all its keys at once, in three columns; it had to be
  scrolled, sideways too. A dialog, the command palette and an open list no longer get a
  rectangular focus outline inside their rounded corners. (#15)
- Window: the `[` and `]` keys set the cursors on keyboards where they are typed with AltGr
  (German, French and others); they did nothing there. (#15)
- Window: while a dialog is open (the keyboard map, the question before an output is switched
  on), the window's shortcuts no longer act on what is behind it; Ctrl W closed the capture. (#15)
- Window: zoomed far into a long capture, the selection and a marker's stretch are drawn exactly
  where they end, and decoded data, packets and problems that lie before the view no longer
  leave a mark at its left edge. (#15)
- Window: a drag in the waveform that the system ends (a touch that turns into a scroll) no
  longer leaves the view following the pointer. (#15)
- Window: Measurements goes back to the first channel when the virtual analog channel it
  measured is removed, instead of reporting an error. A text field committed with Enter and then
  left sends its change once. With many captures open, a tab keeps its name and close button. (#15)

## [0.1.0] - 2026-12-07

The first release. This repository continues the first code base (`logica-rust`) in a new
structure, with a fresh history.

### Added

- Devices: the FNIRSI DLA-32 Plus captures in Buffer and Stream from 1 MS/s to 1 GS/s, with a
  -5 V to +5 V threshold, a hardware trigger of up to 16 levels with a chosen position, and four
  PWM outputs that are off by default and that only the person can switch on. On Windows the
  analyser needs the WinUSB driver.
- Devices: the FNIRSI DLA-16 Plus is recognised by its `DL16` reply and captures 16 channels with
  the same rates, Buffer/Stream modes, threshold and four PWM outputs as the DLA-32 Plus; its
  trigger has one level, because advanced triggering is a DLA-32 Plus feature. The driver also
  uses the USB port path as the device id when the analyser reports its shared placeholder serial,
  so two units no longer collide. `dla_check` follows the model: 32 channels and two trigger
  levels on a DLA-32 Plus, 16 and one on a DLA-16 Plus. `dla_probe` reports the connected
  analyser without starting a capture or switching an output on. The device documentation now
  records the FPGA/DDR3 parts, the current DLA-32 status and package comparison, and the ways to
  dump the SPI flash and, where possible, the MCU; dumps stay local. (#5)
- Devices: the Saleae Logic Pro 16 is recognised and listed with its published channels and
  rates, marked "In progress" in the analyser list; its driver loads the bitstream and firmware
  from the installed Logic 2, runs the session and configuration, and has a D0 6.25 MS/s Stream
  path. Other settings are refused with the reason, and the capture start and stream remain
  unverified on hardware (the application's live-pair traffic is the remaining unknown).
- Devices: the virtual analyser `logica-vla`, for live capture without hardware.
- Files: open FNIRSI `.demo`, sigrok `.sr` and VCD files; save `.lacap`, Logica's own
  single-file format, which recovers from an interrupted save.
- Decoders: UART, SPI, I²C, I²S, CAN, JTAG, SWD, PWM, NEC infrared, DHT, WS2812, 1-Wire and
  DMX512, and custom protocols described as JSON, with automatic detection that gives its
  evidence.
- Virtual analog channels from digital data: serial ADCs on SPI and I²C, a parallel bus, a PWM
  level, PDM, and math channels, with measurements, search and CSV export.
- MCP: a server with tools to open, capture, decode, search, measure and render, through
  `logica mcp` or over HTTP on the local machine.
- CLI: `logica inspect`, `logica convert`, `logica open` and `logica mcp`.
- Window: a new design in a dark and a light theme. Captures open in tabs; each trace carries
  its name, shows its high and low level, and the channels of a protocol form a group with the
  decoded data inside. "Decoders" lists the protocols it found, the table below lists the frames, two
  cursors measure time, and the activity panel shows what you and agents did, with undo.
- Window: an analyser panel to capture from a device: mode, sample rate, duration, threshold and
  channels, a trigger built from steps, and the PWM outputs, each switched on only after you
  confirm it. It says what is wrong with the settings before you start, and a running capture
  follows the newest data until you look back.
- Window: an inspector next to the waveform. Add a decoder by hand and change its name,
  channels, settings and how its data is written; rename, colour and hide channels; set, name
  and remove markers. Each change can be undone.
- The app, its windows and its installers carry the Logica icon.
- Window: search (Ctrl+F) for decoded content, edges and pulses, with a list of hits to step
  through, and measurements (Ctrl+M) of a channel over the selection or the view.
- Window: add, change and remove virtual analog channels from the list of channels, and export
  their values as CSV.
- Window: a command palette (Ctrl+K) that finds every command, capture, decoder, channel and
  marker, and a list of the keyboard shortcuts (F1).
- Window: virtual analog channels can be searched (crossings of a level, stretches above, below
  or between values) and measured (mean, RMS, extremes), and their values are shown at the
  cursors.
- Window: a trigger step can be asked to happen several times and to keep triggering, and a
  marker can be moved to cursor A or stretched over the selection.
- Window: the side panel, the inspector and the decoded data can be resized by dragging their
  edge or with the arrow keys, and keep their size.
- Window: a minimap above the waveform shows the whole capture and where the view is in it,
  and moves the view by dragging, a click or the keys. It can be switched off in the settings.
- Window: a channel can have any colour, chosen in a colour picker or written as hex, besides
  the ready-made ones.
- Window: a marker is moved by dragging its flag on the time scale.
- Window: one "Decoders" button opens a panel that lists the decoders, finds protocols on all
  channels or on chosen ones, and adds a decoder by hand. A look only lists what it found,
  each with its channels and how sure it is; a find is decoded when you add it.
- Window: the analyser panel has "About this analyser": firmware, serial number, connection,
  USB port and driver, what the analyser can do, and a button to copy it all for a report.
- Window: decoded data under a signal is drawn as rounded chips, and a decoder can show a
  second line with each whole packet as one text ("Show a packet line" in its settings).
- MCP and command API: `decode` (`decoder.add`, `decoder.update`) takes `packetLine`, and
  `waveform.get` returns the packets for it.
- MCP and command API: `summarize` (`analysis.detect`) takes `channels` to look only at the
  channels named.
- Window: opening a large file and other long work is shown in a card with the time it has
  run, and a message that something failed stays until it is dismissed.
- Window: the decoded table lists every frame, reading on as it is scrolled, and can be
  narrowed to frames containing a text or to those with a problem.
- Window: several analysers capture into one capture from the analyser panel, lined up at
  their starts or by a signal they share.
- Window: a capture that fails before its first data says why in a notice.
- Window: channels can be grouped by hand under a name, from a channel's settings.
- Window: the list of search hits shows the time between one hit and the next.
- Window: a virtual analog channel's row is made taller or shorter by dragging its lower edge.
- Window: in Buffer mode the analyser panel shows the longest capture for the channels chosen,
  because they share the analyser's memory, and says so when a length does not fit.

### Changed

- Window: cursors are placed with "Measure a stretch" (Ctrl+Shift+M, or its button in the
  toolbar) instead of a plain click. While it is on, a guide follows the pointer and snaps to
  the edges of the channel under it, at any zoom; the first click places cursor A, the second
  cursor B, and the stretch between them is selected and measured on that channel. A click
  without it places nothing, and Alt and a click no longer sets cursor B. (#10)
- Docs: the README's analyser flowchart no longer includes the Saleae node, whose parentheses
  broke Mermaid rendering, and the README no longer lists the Saleae Logic Pro 16, whose
  capture is not verified; its driver and documents are unchanged. (#6, #10)
- Devices: the Saleae Logic Pro 16 documentation now says "in progress": the D0 path is written,
  the capture start is unverified, and other settings are refused. (#5)
- The project is restructured: one crate per device under `devices/`, the file importers in
  their own crate, a smaller set of documents, and reserved places for open firmware and FPGA
  code for the DLA.

### Fixed

- Window: the waveform no longer goes blank at its sides while zooming or panning. It was read
  again only once the wheel or the drag rested; now it is read continuously while the view
  moves, with a margin to either side that is drawn at once. (#10)
- Devices: the FNIRSI DLA driver waits after opening, after a stop and after a change of an output
  before it configures a capture; without that wait the analyser ignored the setup, so the first
  capture could run with the previous threshold, rate or channel set. A stopped Stream is drained
  too, so the next capture no longer starts with its tail, and reopening the analyser right after
  closing it retries the interface claim. (#8)

[Unreleased]: https://github.com/felix-homelab/logica/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/felix-homelab/logica/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/felix-homelab/logica/releases/tag/v0.1.0
