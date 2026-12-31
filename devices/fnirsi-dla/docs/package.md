# The firmware package

One file, `logica-dla32-X.Y.Z.fw` or `logica-dla16-X.Y.Z.fw`, holds our MCU firmware (`firmware/application`) and our FPGA
design (`gateware/`), because the two only work as a pair (ADR 0019,
[#240](https://github.com/felix-homelab/logica/issues/240)). This page is its format. The reader and
the writer are `protocol/src/package.rs` (`Package::decode`, `Package::encode`); there is no other.

Each [DLA firmware release](https://github.com/felix-homelab/logica/releases?q=dla-firmware) holds
one for each model; **no release of Logica carries one**, and the app offers the one its build
carries ([where it goes](../../../apps/desktop/firmware/README.md)) or takes a file the person
chooses. The driver updates an analyser from one ([below](#an-update-from-it)). On a device that
has run on one DLA-32 Plus ([first flash write](first-flash-write.md),
[the firmware](../../../firmware/application/README.md#the-package-of-010-on-a-device)), and on no
DLA-16 Plus. FNIRSI's own file has another format
([FIRMWARE.md](FIRMWARE.md), "The container").

The package holds no bootloader (ADR 0017), no time and no signature. Its checksums find damage,
not forgery: they say nothing about who made the file.

## The file

Numbers are unsigned, 32 bits, little-endian, unless a field says otherwise. Nothing is aligned or
padded.

| Bytes | Content |
|---|---|
| 0 to 7 | the mark, `LogicaFW` in ASCII |
| 8 to 11 | the format, 1 |
| 12 to 15 | the length of the whole file in bytes, with the checksum |
| 16 to length - 5 | the fields |
| the last 4 | the CRC-32 of everything before it |

The CRC-32 is the bootloader's: reflected, polynomial `0xEDB88320`, start and end `0xFFFFFFFF`; of
`123456789` it is `0xCBF43926`.

A file is at least 20 bytes and at most 17,825,792 (`0x1100000`): both images at their largest and
room for fields to come.

## The fields

A field is its tag (4 bytes), the length of its body (4 bytes) and the body. **Fields stand in the
order of their tags, each tag once**, so a package can be written in one way only.

| Tag | Always there | Body |
|---|---|---|
| 1 device | yes | 2 bytes: the family, 1 for the DLA-16/32 Plus, and the model byte, `0xFA` DLA-32 Plus or `0xFC` DLA-16 Plus |
| 2 version | yes | 3 bytes: major, minor, patch of the package's own version (ADR 0022), without `-rc.N` |
| 3 bootloader | yes | 1 byte: the lowest protocol of our bootloader that can write it, 1 today, never 0 |
| 4 interface | yes | a number: the interface the firmware and the design share ([packed-stream.md](packed-stream.md), tag 14 of the design's report), 1, or 2 for a design that sends blocks of changes; never 0 |
| 5 MCU firmware | yes | the CRC-32 of the image, then the image: 1 to 61,440 bytes, linked at `0x1000` of the code flash |
| 6 FPGA image | yes | the CRC-32 of the image, then the image: 1 to 16,777,216 bytes (the flash U38), for address 0 of U38. Our builds give 763,724 bytes |
| 7 test | no | empty. The package was made to try Logica and is not for an analyser |
| 8 never ran | no | empty. No owner has reported yet that our firmware works on the model in tag 1, or it has never run there. Every package for a model outside `RAN_ON` (`protocol/src/package.rs`), today the DLA-16 Plus, has it |
| `0x80000001` design's name | no | 1 to 32 bytes of UTF-8 without control characters: the name in the design's report |
| `0x80000002` commit | no | 20 bytes: the Git commit both images were built from |

- **Bit 31 of a tag says that a reader may skip it.** A reader skips an unknown tag with the bit
  set, whatever its body, and refuses the file for an unknown tag without it. So tag 7 has no
  bit 31: a reader that did not know it would refuse the package. Nor has tag 8: Logica 0.3.x
  cannot ask the person about it, so it refuses the package with "Update Logica". A package for the
  DLA-32 Plus does not have it and installs there as before.
- **A known body has exactly the length given here.** Something new gets a tag of its own; a body
  is never made longer.
- An image's CRC-32 is over the image as it lies in the file. The driver fills an image up to a
  multiple of 4 bytes with `0xFF` before it writes it; the bootloader's CRC-32 of the flash is then
  over the filled image.
- The format number changes only for what the tags cannot express. Bytes 0 to 11 stay as they are in
  every format.

## What a reader checks, in this order

1. The mark; then the format: a higher one is refused with "Update Logica", before anything after
   it is looked at.
2. The length, against the limits and the file: shorter and longer files are both refused.
3. The CRC-32 of the file.
4. Each field: inside the file, in order, known or optional, its body's length, an image's size and
   then its CRC-32.
5. That every field that is always there is, and the limits in the table.

Whether a package fits an analyser is a second question (`Package::check_for`), asked before
anything is written: not a test package, the analyser's model byte, a bootloader protocol at least
as high as tag 3, and an interface this version of Logica knows.

The writer refuses what a reader would, and a design whose interface number the firmware beside it
does not work with, and a package without tag 8 for a model that needs it. It works with its own (`design::INTERFACE`, 1) and with 2
(`design::INTERFACE_CHANGES`, 2026-12-27), where only the stream differs, which the firmware passes on
unread. The number is given to the writer: it cannot be read out of an image.

## An update from it

The driver (`driver/src/firmware.rs`) takes a package where it takes FNIRSI's file, and writes both
the same way ([DESIGN.md](../../../firmware/bootloader/DESIGN.md#an-update-as-the-host-does-it)):

1. The engine reads no file larger than a package can be. The driver looks for the mark, then
   reads the whole package as above.
2. The analyser is asked for its model byte, and its bootloader for its protocol;
   `Package::check_for` decides. An analyser of no known model gets nothing.
   A driver can have the person tick that they know before anything is written (`confirm` of
   `firmware.inspect`, `confirmed` of `firmware.update`); this driver asks for none. For a package
   for the DLA-16 Plus the plan says what was tried on that model.
3. Both images are compared with what the analyser holds, by CRC-32.
4. If U38 differs: the record in force loses "FPGA image whole", then U38 is written and compared.
   If the application differs, it is written and compared. One commit then records it as ours,
   with the watchdog on (FNIRSI's file: as FNIRSI's, with the watchdog off).
5. The analyser restarts.

Everything up to 3 is refused before anything is written, and an analyser that was sent into its
bootloader for the update is then restarted into its firmware.

- **The plan says from which version to which the update goes.** The installed one is read from
  bytes 4 to 11 of the application (`LGFW` and the version), one word at a time from its CRC-32,
  when the flash holds the application of the record in force. A lower number is said and
  allowed: nothing is decided by comparing versions (ADR 0022).
- **A package without tag 8 is held to the same.** Every package says its model (tag 1), so one from
  before 2026-12-29 is refused on the other model like any other. Since the maintainer's
  decision of 2026-12-31 Logica asks for no tick on the DLA-16 Plus, with the tag or without it, and
  says in the plan what was tried there (ADR 0025). The package of 0.1.0 is published with the tag.
  Packages for that model keep it: Logica 0.3.x refuses a tag it does not know, and would install a
  package without it without saying anything.
- **A U38 that sleeps is not written.** A load of a design over USB can leave it so: it reads as
  all ones and takes no write (seen on a device on 2026-12-24). When the whole range of the image
  reads as all ones or all zeros although a record that matches the application says "whole", the
  update is refused, the old pair still starts, and the person is told to unplug the analyser.
  Without such a record U38 may really be empty; the bootloader waits already, and the update
  stops at the first erase or program that U38 does not do.
- **Bootloader 0.1.0 gets no other FPGA image.** It cannot write U38 (seen on a device on
  2026-12-26) and reports the same protocol as 0.1.1, which can, so it is known by the CRC-32 of its
  4,072 bytes. If the FPGA image differs, the update is refused before anything is written, a
  package and FNIRSI's file alike. An update of the application alone goes through.
- `dla_boot` refuses a package wherever it takes a plain image or FNIRSI's file.

## An example

A test package of version 0.1.0 for the DLA-32 Plus, with the made-up images `01 02 03 04` and
`aa 55 aa 55 05` and the design's name `demo`:

```text
4c 6f 67 69 63 61 46 57 01 00 00 00 73 00 00 00
01 00 00 00 02 00 00 00 01 fa 02 00 00 00 03 00
00 00 00 01 00 03 00 00 00 01 00 00 00 01 04 00
00 00 04 00 00 00 01 00 00 00 05 00 00 00 08 00
00 00 cd fb 3c b6 01 02 03 04 06 00 00 00 09 00
00 00 92 0a 2f 63 aa 55 aa 55 05 07 00 00 00 00
00 00 00 01 00 00 80 04 00 00 00 64 65 6d 6f d6
00 13 7d
```

`protocol/tests/package.rs` compares these bytes with what the writer gives.

## The tool

```sh
cargo run -p logica-fnirsi-dla-protocol --example package -- write <folder> application.bin design.bin version=0.1.0 interface=1 design="fast release" commit=<40 hex digits>
cargo run -p logica-fnirsi-dla-protocol --example package -- show logica-dla32-0.1.0.fw
```

`write` names the file itself; `test` marks a test package, whose name ends in `-test.fw`. The
DLA-16 Plus's file of release 0.1.0 has `-experimental` in its name; later ones do not. The
FPGA image is the `.bin` of the build, not the `.sbit`. The tool talks to no device.
