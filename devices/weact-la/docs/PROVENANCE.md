# Provenance

Rule: facts only ([clean-room.md](../../../docs/development/clean-room.md)). Written with an AI
assistant (#324).

## Sources

All looked at on 2026-12-25.

| Source | Used for |
|---|---|
| `doc/protocol.md` of [WeActStudio.U3LogicAnalyzer](https://github.com/WeActStudio/WeActStudio.U3LogicAnalyzer) at `366c13e`, **without its appendix**, fetched by its own address. The appendix was cut off by a script before the file was read. It has no code blocks | the protocol |
| `Firmware/README.md` of WeActStudio.LogicAnalyzerV2 at `36a5053` | how WinUSB is bound on Windows |
| README of WeActStudio.U3LogicAnalyzer (GPL-3.0-or-later) | licence, origin, that a protocol description exists |
| README of [WeActStudio.LogicAnalyzerV2](https://github.com/WeActStudio/WeActStudio.LogicAnalyzerV2) at `36a5053`, its user guide `Doc/usage.md`, and the file names in its top folder and `Firmware/` | specifications, pins, applications, limits |
| README of CH32H417_LogicAnalyzer_Upgrade (GPL-3.0) | the other USB IDs, the application slots |
| [CNX Software, 2026-11-12](https://www.cnx-software.com/2026/11/12/weact-logic-analyzer-v2-a-10-usb-3-0-logic-analyzer-board-compatible-with-sigrok-pulseview/) | chip details, that the firmware is closed |
| WCH, CH32H417 datasheet (a distributor's copy) | pin supply and input limits |
| A connected device: the system's USB registry, its configuration descriptor and BOS | the descriptors |

The maker says its protocol description is meant for writing other hosts without reading its
driver, and that it states interface facts only. Its facts are written here in our own words; its
text is not copied.

**Not opened:** any source file of these repositories or of any sigrok project, the description's
appendix, `doc/acquisition-sequence.md`, the upgrade tool's code, any firmware image and any
vendor program.

## Not verified

Everything in [PROTOCOL.md](PROTOCOL.md): no vendor command and no bulk transfer has been sent to
a device.

## Firmware of our own

[programming.md](programming.md) (#331) has its own list of sources, with their licences, all looked
at on 2026-12-25: the maker's READMEs, WCH's datasheet and manuals of the CH32H417, and the
documentation of open tools. The maker's example application, WCH's SDK and its libraries were
**not** opened; only their file names were listed. No firmware image was downloaded or read out, and
nothing was sent to a device.
