# Facts for a USB 3 device stack on the CH569

**A research note, not a design.** The sections up to "Read on a device" were written before
there was any code and are kept as they were; what the device showed since is in that section.
The stack it prepared is in [`application/`](application/README.md) and runs on a DLA-32 Plus.

Written on 2026-12-14 by an AI agent (Claude) as a research task. Nothing had been tried on a
device then, no vendor binary was opened and nothing was disassembled. This is a facts document, not a
design: it says what the hardware is known to need, where each fact comes from and how sure it is.

## How to read the marks

Every statement carries one of these marks.

| Mark | Meaning |
|---|---|
| **[D]** | Documented by WCH for the CH569: the datasheet `CH569DS1` (the copy read is the Chinese V1.0). |
| **[D-H4]** | Documented by WCH for another chip, the CH32H417, whose USBSS link registers carry the same names and bit positions. Read through the `ch32-data` register description (MIT or Apache-2.0), which names the reference manual and the vendor header as its sources. For the CH569 this is an **inference by analogy**; where the CH569 example constants agree bit for bit, that is said. |
| **[E-bsp]** | Seen in example code: `hydrausb3/wch-ch56x-bsp` (Apache-2.0), mainly `drv/CH56xSFR.h` and `usb/usb_devbulk/`. |
| **[E-lib]** | Seen in example code: `hydrausb3/wch-ch56x-lib` (Apache-2.0), `src/wch-ch56x-lib/usb/`. |
| **[E-mit]** | Seen in example code: the local clone of `megabyte1024/fnirsi-dla-firmware` (MIT), which runs on the DLA-16 Plus. |
| **[S]** | A fact of the USB 3.x specification, written from memory. Check each against the specification before relying on a number. |
| **[O]** | Our own repository: code that runs on a device, or a fact the maintainer wrote down. |
| **[I]** | Inference of this document. Not stated by any source. |

**The most important finding first: WCH does not document the USB 3 block.** Chapter 17 of the
datasheet is one page: a description, the base address `0x40008000`, a feature list, and the
sentence that applications should use the supplied subroutine library **[D]**. There is no register
table for USBSS in the datasheet, and WCH's own examples ship the USB 3 device stack as a binary
library (`libCH56x_USB30_device_lib.a`). Every register-level fact about USBSS below is therefore
"seen in example code" or an analogy to the CH32H417, never "documented for the CH569".

**Where the register facts come from, and the maintainer's decision on it.** The source-form
USB 3 handlers in `wch-ch56x-bsp` and `wch-ch56x-lib` are published under Apache-2.0 with WCH's
and the HydraUSB3 author's copyright notices. A Quarkslab blog post says the HydraUSB3 author
reverse-engineered WCH's USB 3 and SerDes implementation to make an open one, and presented that
at GreHack 2022. So the facts taken from these files are, at one remove, facts somebody else
obtained from WCH's binary library. **On 2026-12-14 the maintainer allowed the HydraUSB3 code as
a source of facts for our USB 3 stack**, and more generally every source whose licence reading
it for facts does not break. The rule stays as it is otherwise: facts only, nothing copied,
translated or ported; the slides of that talk and WCH's binary are not opened; WCH's own example
repository has no licence and its code is not read.

## 1. The USBSS register map

Base address `0x40008000` **[D]**. All registers are 32 bits wide in the header **[E-bsp]**. The
datasheet's memory map gives USBSS the range `0x40008000`–`0x400083FF` **[E-bsp]** (header comment)
and shows it in the block diagram **[D]**.

### 1.1 All registers, by address

Names and addresses are from the `USBSS_TypeDef` structure in `drv/CH56xSFR.h` **[E-bsp]**. The
"used" column says whether any example touches the register in device mode.

| Address | Name | Used | What is known |
|---|---|---|---|
| `0x40008000` | `LINK_CFG` | yes | Link configuration, section 1.2 |
| `0x40008004` | `LINK_CTRL` | yes | Link control, section 1.3 |
| `0x40008008` | `LINK_INT_CTRL` | yes | Link interrupt enables, section 1.4 |
| `0x4000800C` | `LINK_INT_FLAG` | yes | Link interrupt flags, section 1.4 |
| `0x40008010` | `LINK_STATUS` | yes | Link status, section 1.5 |
| `0x40008014` | `LINK_HP_BUF_CTRL` | no | Name only. Header packet buffers, by the name **[I]** |
| `0x40008018` | `LINK_ERR_STATUS` | no | Name only |
| `0x4000801C` | `LINK_ERR_CNT` | no | Name only. No bit layout known |
| `0x40008020` | `USB_CONTROL` | yes | Section 1.6 |
| `0x40008024` | `USB_STATUS` | yes | Section 1.7 |
| `0x40008028` | `HOST_STATUS` | no | Host mode |
| `0x4000802C` | `USB_RX_LEN` | no | Name only. The examples read lengths from the endpoint registers instead |
| `0x40008030` | `USB_ITP` | read | Passed to the timestamp callback, section 1.7 |
| `0x40008034` | `USB_ITP_ADJ` | no | Name only |
| `0x40008038` | `LINK_ISO_DLY` | no | Name only. On the CH32H417 the register of that name takes the value of Set Isochronous Delay **[D-H4]** |
| `0x4000803C` | `LINK_STREAM_ID` | no | Name only. Bulk streams, by the name **[I]** |
| `0x40008040` | `LINK_ROUTE_STRING` | no | Host mode behind hubs, by the name **[I]** |
| `0x40008044` | `USB_FC_CTRL` | yes | Flow control: sends ERDY, section 1.9 |
| `0x40008048` | `LMP_TX_DATA0` | yes | Link management packet to send, word 0, section 1.8 |
| `0x4000804C` | `LMP_TX_DATA1` | yes | word 1 |
| `0x40008050` | `LMP_TX_DATA2` | yes | word 2 |
| `0x40008054` | `LMP_PORT_CAP` | no | Name only |
| `0x40008058` | `LMP_RX_DATA0` | read | Last received link management packet, word 0 |
| `0x4000805C` | `LMP_RX_DATA1` | no | word 1 |
| `0x40008060` | `LMP_RX_DATA2` | no | word 2 |
| `0x40008064`–`0x4000806C` | `TP_RX_DATA0`–`2` | no | Name only. A received transaction packet, by the name **[I]** |
| `0x40008070` | `UEP_CFG` | yes | Endpoint enables, section 1.10 |
| `0x40008074` | `UEP0_DMA` | yes | Buffer of endpoint 0, both directions. **Reads back as 0** (HydraUSB3 issue, section 8) |
| `0x40008078` | `UEP0_RX_CTRL` | yes | Section 1.11 |
| `0x4000807C` | `UEP0_TX_CTRL` | yes | Section 1.11 |
| `0x40008080` | `UEP1_TX_DMA` | yes | |
| `0x40008084` | `UEP1_RX_DMA` | yes | |
| `0x40008088` | `UEP1_RX_CTRL` | yes | |
| `0x4000808C` | `UEP1_TX_CTRL` | yes | |
| `0x40008090` | `UEP2_RX_DMA` | yes | **Note the order: for endpoint 2 the header has RX before TX**, unlike endpoints 1 and 3 to 7 |
| `0x40008094` | `UEP2_TX_DMA` | yes | |
| `0x40008098` | `UEP2_RX_CTRL` | yes | |
| `0x4000809C` | `UEP2_TX_CTRL` | yes | |
| `0x400080A0` + 16·(n−3) | `UEPn_TX_DMA`, n = 3…7 | yes | |
| `0x400080A4` + 16·(n−3) | `UEPn_RX_DMA` | yes | |
| `0x400080A8` + 16·(n−3) | `UEPn_RX_CTRL` | yes | |
| `0x400080AC` + 16·(n−3) | `UEPn_TX_CTRL` | yes | Last one, endpoint 7, at `0x400080EC` |
| `0x400080F0` | `UX_EXIT_TIMER` | no | Name only |

The control registers are regular: `UEPn_RX_CTRL` is at `0x40008078 + 16·n` and `UEPn_TX_CTRL` at
`0x4000807C + 16·n` for n = 0…7 **[E-bsp]** (the helpers index them that way). The DMA registers
are not regular: see endpoint 2. The MIT firmware writes `UEP2_RX_DMA` and `UEP2_TX_DMA` by these
names with different buffers and works on the DLA-16 Plus **[E-mit]**, which supports the header's
order; WCH's own bulk example points both at one buffer, so it would not notice a swap **[E-bsp]**.

Only endpoints 0 to 7 exist in USB 3 mode **[E-lib]** (the library rejects 8 to 15; the Quarkslab
post says the same). No PHY, SerDes or PLL register of the USB 3 block is written by any example:
the whole PHY is driven through `LINK_CFG` and `LINK_CTRL` **[E-bsp]**. The CH32H417 has an
indirect PHY register pair at offsets `0x1F8`/`0x1FC` that its reference manual does not document
**[D-H4]**; nothing says the CH569 has it.

### 1.2 `LINK_CFG` (`0x40008000`)

| Bits | Name in the CH569 header | Meaning | Mark |
|---|---|---|---|
| 0 | — | CH32H417: `LINK_DOWN_MODE`, the port type (downstream-facing when set) | [D-H4] |
| 1 | `TERM_EN` | Receiver termination on. The device is visible to a host's Rx.Detect only with this set | [E-bsp], meaning [D-H4] |
| 2 | — | CH32H417: swap the polarity of SSTX and SSRX | [D-H4] |
| 3 | `PIPE_RESET` | Reset of the PHY interface | [E-bsp], [D-H4] |
| 4 | — | CH32H417: go to compliance mode when Polling.LFPS times out | [D-H4] |
| 5 | `LFPS_RX_PD` | LFPS receiver off when set | [E-bsp], [D-H4] |
| 6 | `CFG_EQ_EN` | Receiver equalisation on | [E-bsp], [D-H4] |
| 7 | — | CH32H417: transmitter swing (low swing saves power, shortens reach) | [D-H4] |
| 9:8 | `DEEMPH_CFG` = bit 8 | Transmitter de-emphasis: 0 = −6 dB, 1 = −3.5 dB, 2 = none, 3 reserved. The examples write 1 | [E-bsp], values [D-H4] |
| 15 | — | CH32H417: state machine to disabled mode | [D-H4] |
| 16 | — | CH32H417: `LINK_U1_ALLOW`. Set: a host's request to enter U1 is accepted. Clear: it is refused | [D-H4] |
| 17 | — | CH32H417: `LINK_U2_ALLOW`, the same for U2 | [D-H4] |
| 21 | — | CH32H417: link timer values of USB 3.2 instead of USB 3.0 | [D-H4] |
| 31 | — | CH32H417: reset of the link layer, its state machine and all its flags | [D-H4] |

Values the examples write **[E-bsp]**, **[E-lib]**:

- `0x140` at start: equalisation on, de-emphasis −3.5 dB, termination still off.
- then `|= 0x2`: termination on.
- `0x142` (written whole) when the link leaves a low-power state.
- `0x28` when the block is switched off: PHY interface in reset, LFPS receiver off.

If bits 16 and 17 mean on the CH569 what they mean on the CH32H417, the examples never allow U1 or
U2, and the hardware refuses a host's request by itself **[I]**. The examples nevertheless handle
"go to U1/U2/U3" flags, so this is open (section 9).

### 1.3 `LINK_CTRL` (`0x40008004`)

| Bits | Name in the CH569 header | Meaning | Mark |
|---|---|---|---|
| 1:0 | `POWER_MODE_0`…`3` | Power state of the PHY, P0 to P3 of the PIPE interface: P0 running, P1 and P2 lower power, P3 lowest with the PHY's 125 MHz clock off. P3 after reset | [E-bsp], meaning [D-H4] |
| 4 | `GO_DISABLED` | Puts the link into SS.Disabled. Stays until software clears it | [E-bsp], [D-H4] |
| 5 | — | CH32H417: go to SS.Inactive, clears itself | [D-H4] |
| 6 | — | CH32H417: go to Recovery, clears itself. (The CH569 header calls bit 6 `LINK_TXEQ`, which is the name of a `LINK_STATUS` bit; no example uses it.) | [D-H4], [E-bsp] |
| 7 | — | CH32H417: go to Rx.Detect, to be set in P2, clears itself | [D-H4] |
| 8 | `TX_WARM_RESET` | Example: set by the device while it handles a warm reset and cleared when the host's warm reset is over. On the CH32H417 the bit "sends a warm reset", which is a host's action | [E-bsp]; the two readings disagree |
| 9 | `TX_Ux_EXIT` | Start leaving a low-power state, clears itself | [E-bsp] name, [D-H4] |
| 12 | `POLLING_EN` | After a far-end termination was found, lets the link start Polling | [E-bsp], [D-H4] |
| 13, 14, 15 | — | CH32H417: send a request to enter U1, U2, U3 | [D-H4] |
| 23:16 | `TX_HOT_RESET` = bit 16 | CH32H417: link configuration field of the training sequences the port sends; bit 0 of that field is "reset" in the specification. The example clears bit 16 at the end of a hot reset | [E-bsp], [D-H4], [S] |
| 31:24 | `RX_HOT_RESET` = bit 24 | CH32H417: link configuration field of the received training sequences | [E-bsp], [D-H4] |

Values the examples write **[E-bsp]**: `0x12` (P2 and "go disabled") as the first step of start;
`0x2` (P2, "go disabled" released) as the last; `0x13` (P3 and "go disabled") to switch off.

**The power state must not be changed while `LINK_STATUS` bit 2 is set.** Every change in the
examples first waits for that bit to be clear, then clears bits 1:0 and sets the new value
**[E-bsp]**. The wait has no timeout there, except at start (section 3.1).

### 1.4 `LINK_INT_CTRL` (`0x40008008`) and `LINK_INT_FLAG` (`0x4000800C`)

Enable and flag share bit positions. A flag is cleared by writing a 1 to it **[E-bsp]**. Names
are from the CH569 header **[E-bsp]**; the meanings in the last column are the CH32H417's
**[D-H4]**, and all bit positions agree.

| Bit | CH569 name | Meaning |
|---|---|---|
| 0 | `LINK_RDY_FLAG` | The link is in U0 and link initialisation is done |
| 1 | `LINK_RECOV_FLAG` | The link entered Recovery |
| 2 | `LINK_INACT_FLAG` | The link entered SS.Inactive |
| 3 | `LINK_DISABLE_FLAG` | The link entered SS.Disabled |
| 4 | `LINK_GO_U3_FLAG` | The link entered U3 |
| 5 | `LINK_GO_U2_FLAG` | The link entered U2 |
| 6 | `LINK_GO_U1_FLAG` | The link entered U1 |
| 7 | `LINK_GO_U0_FLAG` | The link entered U0 |
| 8 | `LINK_U3_WAKE_FLAG` | Leaving U3 timed out (10 ms) |
| 9 | `LINK_Ux_REJECT_FLAG` | The partner refused a low-power request |
| 10 | `TERM_PRESENT_FLAG` | The far-end termination appeared or went away |
| 11 | `LINK_TXEQ_FLAG` | The Polling handshake is done; the link waits for software to set P0 before it goes on to equalisation training |
| 12 | `LINK_Ux_EXIT_FLAG` | LFPS received: the partner asks to leave U1, U2 or U3 |
| 13 | `WARM_RESET_FLAG` | The state of the received warm reset changed |
| 14 | `U3_WAKEUP_FLAG` | LFPS seen while the PHY is in P3 |
| 15 | `HOT_RESET_FLAG` | A hot reset was received |
| 20 | `LINK_RX_DET_FLAG` | The link entered Rx.Detect; software sets P2 |

The CH32H417 has more flags (16 to 19, 21 to 23, 26 to 31) **[D-H4]**; nothing says whether the
CH569 has them.

The examples enable `0x0010BC7D`: bits 0, 2, 3, 4, 5, 6, 10, 11, 12, 13, 15 and 20 **[E-bsp]**.
Not enabled: Recovery (1), U0 (7), the two U3 flags (8, 14) and the refusal (9).

### 1.5 `LINK_STATUS` (`0x40008010`)

| Bits | CH569 name | Meaning | Mark |
|---|---|---|---|
| 0 | `LINK_PRESENT` | A far-end receiver termination is present (after Rx.Detect) | [E-bsp], [D-H4] |
| 1 | `RX_WARM_RESET` | A warm reset is being received. On the CH32H417 it rises 18 ms into the host's warm reset | [E-bsp], [D-H4] |
| 2 | — (tested as `& 4`) | Busy: a power state change is in progress | [E-bsp], [D-H4] |
| 3 | — | CH32H417: the link is in U0 and initialised | [D-H4] |
| 5:4 | — | CH32H417: the PHY's current power state | [D-H4] |
| 6 | — | CH32H417: the link is in the equalisation phase of Polling | [D-H4] |
| 11:8 | — | CH32H417: the link state: 0 U0, 1 U1, 2 U2, 3 U3, 4 SS.Disabled, 5 Rx.Detect, 6 SS.Inactive, 7 Polling, 8 Recovery, 9 Hot Reset, 10 Compliance, 11 Loopback | [D-H4] |
| 16 | — | CH32H417: a request to leave a low-power state was received | [D-H4] |
| 18 | — | CH32H417: LFPS is being received | [D-H4] |

Bits 0 to 2 are confirmed by the CH569 examples. Bits 3 and above are the analogy only; the MIT
firmware reads `LINK_STATUS`, `LINK_CFG`, `LINK_CTRL` and `USB_STATUS` out to the host for
debugging **[E-mit]**, which is the cheap way to find out whether bits 11:8 are the state on the
CH569 too.

### 1.6 `USB_CONTROL` (`0x40008020`)

| Bits | CH569 name | Meaning | Mark |
|---|---|---|---|
| 0 | — | CH32H417: DMA on | [D-H4]; set by the examples |
| 1 | `USB_ALL_CLR` | Resets the software-visible configuration; software clears it | [E-bsp], [D-H4] |
| 2 | `USB_FORCE_RST` | Resets the protocol layer and its FIFO; software clears it | [E-bsp], [D-H4] |
| 5 | — | CH32H417: `SETUP_FLOW`: the control endpoint goes into flow control when a setup packet arrives | [D-H4]; set by the examples |
| 16 | — | CH32H417: interrupt enable, transaction finished | [D-H4]; set by the examples |
| 17 | — | CH32H417: interrupt enable, setup received. On the CH569 this may instead enable the "link management packet received" interrupt, because that is what `USB_STATUS` bit 1 means there (section 1.7) | [D-H4], [I] |
| 30:24 | — | The device address. The examples clear bits 31:24 and write the address shifted by 24 | [E-bsp], [D-H4] |
| 31 | — | Set by the example at the start of hot reset handling, cleared with the address shortly after. Meaning unknown | [E-bsp] |

Values written **[E-bsp]**: `0x00030021` at start (bits 0, 5, 16, 17); `0x6` to switch off.

### 1.7 `USB_STATUS` (`0x40008024`)

From how the interrupt handler reads it **[E-bsp]**, **[E-lib]**:

| Bits | Meaning | Mark |
|---|---|---|
| 0 | A transaction on an endpoint finished (or a setup packet arrived). Bits 10:8 and 12 are valid | [E-bsp] |
| 1 | A link management packet arrived; it is in `LMP_RX_DATA0`…`2`. Cleared by writing 2 | [E-bsp] |
| 3 | An isochronous timestamp packet arrived; its counter is in `USB_ITP`. Cleared by writing 8 | [E-bsp] |
| 4 | Unknown. Written as 1 at start (`USB_STATUS = 0x13`) | [E-bsp] |
| 10:8 | The endpoint number the transaction belongs to | [E-bsp] |
| 12 | Its direction: 1 = IN (device to host), 0 = OUT or setup | [E-bsp] |

The CH32H417 differs here: there bit 1 is "setup received", bit 2 "status stage", bit 3 "ping",
bit 4 "timestamp sent" **[D-H4]**. So `USB_STATUS` is **not** the same on the two chips, and the
analogy must not be used for it.

How bit 0 gets cleared is not stated anywhere. The source-form handlers never write 1 to
`USB_STATUS` after an endpoint event; they rewrite the endpoint's control register, which
apparently drops the request **[I]**. The MIT firmware does write `USB_STATUS = 1` at the end of
its own IN handling **[E-mit]**. Which of the two is required is open.

What the register does when a second endpoint's event comes before the first is cleared is not
stated either: whether it names the newer one, keeps both and shows either first, or drops one. Our
firmware is made for all of these and tested against a stand-in for each
(`application/src/events.rs`, #300). It does assume that a register that names no event holds none,
and that an endpoint's sequence number moves with each packet that has gone.
What was seen on a device since is in
[another transfer beside a stream](#another-transfer-beside-a-stream).

### 1.8 The link management packet registers

`LMP_TX_DATA0`…`2` hold the three header words of a packet the device sends; `LMP_RX_DATA0`…`2`
those of the last one received **[E-bsp]**, **[D-H4]** (word n holds bits 32n+31…32n). The
examples always write word 0, then 1, then 2 **[E-bsp]**. What triggers the sending (the write of
word 2, or the link being ready) is not stated.

The field layout of word 0 is the specification's **[S]**, and the header's constants agree
**[E-bsp]**: bits 4:0 the packet type (0 = link management), bits 8:5 the subtype
(1 Set Link Function, 2 U2 Inactivity Timeout, 3 Vendor Device Test, 4 Port Capability,
5 Port Configuration, 6 Port Configuration Response), and from bit 9 the subtype's own fields.

### 1.9 `USB_FC_CTRL` (`0x40008044`): sending ERDY

One write sends an ERDY packet **[E-bsp]**:

| Bits | Meaning |
|---|---|
| 0 | 1 = send |
| 1 | Direction of the endpoint: 1 = IN, 0 = OUT |
| 5:2 | Endpoint number |
| 10:6 | NumP: how many packets the endpoint is ready for |

So endpoint 2 OUT with 3 packets is `0x0C9`, endpoint 2 IN with 1 packet `0x04B`, endpoint 1 IN
with 4 packets `0x107`. For endpoint 0 the examples always write `0x41` (OUT, one packet), also
when the stage that follows is an IN **[E-bsp]**. The older WCH-derived handler writes `0x10001`
in one branch (control OUT with data), a value with bit 16 set whose meaning is unknown; the
library replaced it with `0x41` **[E-bsp]**, **[E-lib]**.

### 1.10 `UEP_CFG` (`0x40008070`)

Bit n (0…7) enables receiving on endpoint n, bit 8+n enables sending on endpoint n **[E-bsp]**.
For endpoint 0 and the pair on endpoint 2 the value is `0x0505`; with a stream on endpoint 1 IN
added, `0x0705`.

### 1.11 `UEPn_TX_CTRL` and `UEPn_RX_CTRL`

Decoded from the helper functions and the constants of the handler **[E-bsp]**, **[E-lib]**.

`UEPn_TX_CTRL` (IN):

| Bits | Meaning | Mark |
|---|---|---|
| 10:0 | Length in bytes of the **last** packet of the burst; the packets before it are full | [E-bsp] |
| 20:16 | NumP. Written: how many packets are ready. Read after the interrupt: how many were **not** sent | [E-bsp] |
| 25:21 | Sequence number of the next packet. Kept by the "clear" mask `0x03E00000` | [E-bsp] |
| 27:26 | Answer to the host: 0 = NRDY, 1 = send data, 2 = STALL, 3 = invalid | [E-bsp] |
| 28 | Called "lpf, end of burst sign". Set whenever data is armed, clear with NRDY | [E-bsp] |
| 31:29 | Unknown. One of them is presumably the completion flag | [I] |

`UEPn_RX_CTRL` (OUT):

| Bits | Meaning | Mark |
|---|---|---|
| 15:0 | Length in bytes of the last packet received (very likely only bits 10:0 count) | [E-bsp] |
| 20:16 | NumP. Written: how many packets the host may send. Read after the interrupt: how many of those did **not** come | [E-bsp] |
| 25:21 | Expected sequence number. Kept by the mask `0x03E00000` | [E-bsp] |
| 27:26 | Answer to the host: 0 = NRDY, 1 = ACK, 2 = STALL, 3 = invalid | [E-bsp] |
| 29 | Endpoints 1 to 7: the burst ended with a short packet. Endpoint 0: the event is the status stage | [E-lib], [E-bsp] |
| 30 | Endpoint 0: the event is a setup packet | [E-bsp] |
| 28, 31 | Unknown | |

The two helpers disagree about the "status" of an OUT event: the older one returns bits 30:28 as a
3-bit value **[E-bsp]**, the newer one only bit 29 **[E-lib]** and adds the remark "at least this
seems to be the case".

Three ways of writing these registers appear, and the stack will need all three **[E-bsp]**:

- **Arm**: OR the new fields into the register (`reg |= nump << 16 | answer << 26 | …`). Because it
  is an OR, the register must have been cleared first.
- **Clear, keep the sequence number**: `reg &= 0x03E00000`. Used after every finished transaction.
- **Clear everything**: `reg = 0`. Used at start, at Set Configuration, and by the MIT firmware
  when an endpoint's halt is cleared **[E-mit]**; it sets the sequence number back to 0, which is
  what the specification asks for in those two cases **[S]**.

For endpoint 0 the handler writes whole values instead: `0x04010000` (ACK, one packet),
`0x14010000 | length` (send one packet of that length), `0x08010000` (STALL) **[E-bsp]**.

### 1.12 The DMA registers

`UEP0_DMA` is one buffer for both directions of endpoint 0: the setup packet arrives in it and the
reply is sent from it **[E-bsp]**. `UEPn_TX_DMA` and `UEPn_RX_DMA` hold the address of the first
packet of a burst. **The hardware advances the address while a burst runs, so the register must be
written again before every new burst** (comment in the WCH-derived example, and done everywhere)
**[E-bsp]**. Within a burst the packets lie back to back, 1,024 bytes apart **[E-bsp]**.

## 2. Clocks and power

- The 30 MHz crystal feeds the USB PHY block, which makes 125 MHz for the USB 3 controller (and
  Ethernet), 60 MHz for the USB 2 controller, and the 480 MHz that is the system PLL clock **[D]**.
  The register table calls the PLL source "480 MHz supplied by the USB PHY" **[D]**. So the PLL the
  firmware already runs from *is* the USB PHY's; there is no separate USB 3 PLL to start.
- 120 MHz system clock: `R8_CLK_PLL_DIV = 0x44`, `R8_CLK_CFG_CTRL = 0x82`, under safe access
  **[O]** (our bootloader does this on a device), **[E-bsp]**. No example changes any clock
  register for USB 3 beyond this.
- The datasheet contradicts itself on the fixed bits: the text of section 3.4 says bits 7:6 must
  be `01` for `R8_CLK_CFG_CTRL` and `10` for `R8_CLK_PLL_DIV`, the register tables say the reverse
  **[D]**. The tables agree with the header and with what runs **[E-bsp]**, **[O]**.
- A 160 MHz system clock "has issues with USB3" (comment in the support package) **[E-bsp]**. Stay
  at 120 MHz.
- Clock gates: `R8_SLP_CLK_OFF1` (`0x4000100D`, safe access) bit 5 `RB_SLP_CLK_USBSS` and bit 4
  `RB_SLP_CLK_USBHS`; 1 = clock off, reset value 0 = on **[D]**. No example touches them for USB.
  A firmware that follows a bootloader should not assume the reset value **[I]**; ours never
  writes the register **[O]**.
- `R8_SLP_POWER_CTRL` (`0x4000100F`) bit 0 `RB_SLP_USBHS_PWRDN` powers the USB 2 block down, reset
  value 0 **[D]**. There is no documented power-down bit for the USB 3 block; its PHY power is
  the P0…P3 field of `LINK_CTRL` **[E-bsp]**.
- `R8_SLP_WAKE_CTRL` (`0x4000100E`) bit 1 `RB_SLP_USBSS_WAKE`, bit 0 `RB_SLP_USBHS_WAKE`: wake from
  sleep by USB 3 or USB 2 **[D]**. Only for sleep modes; not needed for bring-up.
- Safe access (`0x57`, `0xA8` to `0x40001000`) is needed for the clock, sleep and reset registers
  **[D]**, **[O]**. No USBSS register needs it: the examples write them plainly **[E-bsp]**.
- Supply: the PHY has its own pins V33USB (3.3 V) and V12USB (1.2 V) **[D]**. The datasheet gives
  110 mA for the USB 3 block while transferring and 28 mA for the USB 2 block **[D]**.
- Delays the examples use **[E-bsp]**, **[E-lib]**, **[E-mit]**: 20 ms between switching the block
  off and on again (an older commented-out version had 30 ms); 2 ms before that when the far-end
  termination went away; 10 ms before a retry after SS.Disabled; 2 µs after a warm reset; 100 ms
  after clearing the USB 2 control register before USB 3 is started (the MIT firmware only).
  None of these is explained by a source.

## 3. Bringing a device up

### 3.1 The start sequence

As in `USB30_device_init` and its callers **[E-bsp]**, **[E-lib]**:

1. Make sure the USB 2 block is off: write 0 to the 32-bit register at `0x40009000` (control,
   interrupt enable and address of the USB 2 block) **[E-bsp]**, **[E-mit]**.
2. Have the descriptors and the buffers ready, and (in the examples) both interrupts enabled; the
   WCH-derived example says the two interrupts must be on *before* the block is started.
3. `LINK_CFG = 0x140`.
4. `LINK_CTRL = 0x12` (P2, go disabled).
5. Wait until `LINK_STATUS` bit 2 is clear. The examples give up after 5,000,001 loop turns.
6. Write 0 to all 16 endpoint control registers.
7. `USB_STATUS = 0x13`.
8. `USB_CONTROL = 0x00030021`.
9. `UEP_CFG = 0`.
10. `LINK_CFG |= 2` (termination on).
11. `LINK_INT_CTRL = 0x0010BC7D`.
12. `LINK_CTRL = 2` (P2, "go disabled" released). From here the link runs by itself.
13. Set up the endpoints: `UEP_CFG`, the DMA addresses, then arm OUT endpoints with ACK and their
    burst, IN endpoints with NRDY.

Switching off **[E-bsp]**: wait for not busy and set P2; `LINK_CFG = 0x28`; `LINK_CTRL = 0x13`;
`LINK_INT_CTRL = 0`; `USB_CONTROL = 0x6`. A "bus reset" in the examples is: off, 20 ms, start
again.

### 3.2 What the hardware does and what firmware must do

The hardware runs the link state machine: receiver detection, the LFPS handshake, the training
sequences, link commands, header packet acknowledgement and credits, the low-level retries, and
Recovery. Firmware never sees a training sequence **[I]**, from the fact that no example handles
any of it. What firmware does is change the PHY's power state at the right moments and answer two
link management packets. Per flag, as the examples do it **[E-bsp]**, **[E-lib]**:

| Flag | What the examples do |
|---|---|
| `LINK_RX_DET_FLAG` (20) | Clear it; set power state P2 |
| `TERM_PRESENT_FLAG` (10) | Clear it. If `LINK_STATUS` bit 0 is set (a host is there): set P2, then `LINK_CTRL |= POLLING_EN`. If it is clear (the host went away): `LINK_INT_CTRL = 0`, wait 2 ms, switch the block off, wait 20 ms, start again |
| `LINK_TXEQ_FLAG` (11) | Remember that the port capability packet is due; clear the flag; set P0 |
| `LINK_RDY_FLAG` (0) | Clear it. If the port capability packet is due: `LMP_TX_DATA0 = 0x280`, `LMP_TX_DATA1 = 0x00020004`, `LMP_TX_DATA2 = 0`. The link is up: this is the point at which the examples call the connection SuperSpeed and stop the fallback timer |
| `USB_STATUS` bit 1 | If `(LMP_RX_DATA0 & 0x1E0) == 0xA0` (a Port Configuration packet): `LMP_TX_DATA0 = 0x2C0`, `LMP_TX_DATA1 = 0`, `LMP_TX_DATA2 = 0`. Then write 2 to `USB_STATUS` |
| `LINK_INACT_FLAG` (2) | Clear it; set P2 |
| `LINK_DISABLE_FLAG` (3) | Clear it; switch the block off; then either start USB 2 (fallback) or, without fallback, wait 10 ms and start USB 3 again |
| `LINK_GO_U1_FLAG` (6) | Set P1; clear the flag |
| `LINK_GO_U2_FLAG` (5) | Set P2; clear the flag |
| `LINK_GO_U3_FLAG` (4) | Set P2; clear the flag |
| `LINK_Ux_EXIT_FLAG` (12) | `LINK_CFG = 0x142`; set P0; clear the flag |
| `WARM_RESET_FLAG` (13) | Clear it; set P2; switch off, 20 ms, start again; address 0; `LINK_CTRL |= 0x100`; wait until `LINK_STATUS` bit 1 is clear; `LINK_CTRL &= ~0x100`; wait 2 µs |
| `HOT_RESET_FLAG` (15) | `USB_CONTROL |= 1 << 31`; clear the flag; `UEP0_TX_CTRL = 0`; set every IN endpoint to NRDY and every OUT endpoint to NRDY with NumP 0; address 0; `LINK_CTRL &= ~(1 << 16)` |
| `USB_STATUS` bit 3 | A timestamp packet: read `USB_ITP` if wanted, write 8 to `USB_STATUS` |

The meaning of the two packets, from the specification **[S]**: `0x280` in word 0 is a Port
Capability packet (subtype 4) with link speed bit 0 set (5 Gbit/s); word 1 `0x00020004` says 4
header packet buffers and direction "upstream-facing only". `0x2C0` is a Port Configuration
Response (subtype 6) that accepts the speed. Both ports must exchange Port Capability within
**20 ms** of entering U0 (tPortConfiguration), or the link is declared failed **[S]**. The
CH32H417 description says "20 µs" at this place, which is almost certainly a slip for 20 ms.

Things the examples do **not** do, and which a stack must decide on:

- After a hot reset the examples leave the endpoints at NRDY and do not re-arm them; they are
  armed again when the host sets the configuration (the library clears and re-arms all endpoints
  in Set Configuration **[E-lib]**; the WCH-derived example does nothing in Set Configuration
  **[E-bsp]**). The MIT firmware additionally records that a reset happened and resets its
  application state from the main loop **[E-mit]**.
- Recovery is not handled: its flag is not enabled. The MIT firmware reacts to `LINK_RDY_FLAG`
  while a transfer is armed by sending the ERDY for the remaining packets again **[E-mit]**, which
  implies that an ERDY can be lost when the link drops out of U0 (section 8).
- Set SEL (`bRequest` 0x30) and Set Isochronous Delay (0x31) are accepted and ignored; the
  examples call them "not documented", but they are standard requests of USB 3 **[S]**,
  **[O]** (`mcu-firmware.md` names them in the vendor's request table). Set SEL has a 6-byte data
  stage from the host; Set Isochronous Delay has none and carries the delay in `wValue`.
- Timestamp packets: the callback is empty. A bulk-only device does not need them **[S]**.
- Set Feature for U1 enable (48), U2 enable (49) and LTM enable (50), and Function Suspend to the
  interface: not implemented in any example (the cases are empty and answer with success).
- Device-initiated low-power requests: never made.

## 4. Control transfers on endpoint 0

Maximum packet size 512, one buffer of 512 bytes for both directions **[S]**, **[E-bsp]**.
With `SETUP_FLOW` (bit 5 of `USB_CONTROL`) the control endpoint is in flow control after a setup
packet **[D-H4]**: the hardware has acknowledged the setup packet by itself and answers NRDY
until firmware arms the next stage and sends ERDY, which is why every branch of the handler ends
with `USB_FC_CTRL = 0x41` **[I]**, consistent with **[E-bsp]**. Nothing times out on the bus
while firmware thinks; the host waits for the ERDY **[S]**.

The handler's cases, for an event with `USB_STATUS` bit 0 set and endpoint number 0 **[E-bsp]**,
**[E-lib]**:

**A setup packet arrived** (direction bit 12 clear, `UEP0_RX_CTRL` bit 30 set). The 8 bytes are at
the start of the endpoint 0 buffer.

1. `UEP0_RX_CTRL = 0`.
2. Decode the request. For an IN data stage, copy up to 512 bytes of the reply into the same
   buffer.
3. Then one of:
   - IN data stage, n bytes (n ≤ 512): `USB_FC_CTRL = 0x41`; `UEP0_TX_CTRL = 0x14010000 | n`.
     The first data packet has sequence number 0 **[S]**; the handler writes 0 there.
   - No data stage, or an OUT data stage: `USB_FC_CTRL = 0x41`; `UEP0_RX_CTRL = 0x04010000`.
     The one arming serves whichever comes: the data packet or the status stage.
   - Request not supported: `USB_FC_CTRL = 0x41`; then the STALL value `0x08010000` into
     `UEP0_TX_CTRL` when the request's direction is IN, into `UEP0_RX_CTRL` when it is OUT (the
     library; the older handler writes `UEP0_TX_CTRL` in both cases).

**An IN packet was taken** (direction bit 12 set).

- More data to send: copy the next up to 512 bytes into the buffer; `USB_FC_CTRL = 0x41`;
  `UEP0_RX_CTRL = 0`; `UEP0_TX_CTRL = (UEP0_TX_CTRL & 0xEC1FFC00) | (k << 21) | n | 0x14010000`,
  where k is the number of data packets already sent in this transfer. **For endpoint 0 the
  firmware writes the sequence number itself**: 0 for the first data packet, then 1, 2, …
- Nothing more: `USB_FC_CTRL = 0x41`; `UEP0_RX_CTRL = 0x04010000` (to take the status stage);
  `UEP0_TX_CTRL = 0x14010000` (a zero-length packet armed, should the host ask again).

**An OUT event that is the status stage** (direction clear, bit 30 clear, bit 29 set): do what the
request postponed, then `UEP0_RX_CTRL = 0` and `UEP0_TX_CTRL = 0`.

- **Set Address takes effect here**, not when the setup packet arrives: the address is written to
  `USB_CONTROL` bits 30:24 in the status stage **[E-bsp]**. (The specification wants a SuperSpeed
  device to use the new address after the status stage **[S]**.)

**An OUT event that is a data packet** (direction clear, bits 30 and 29 clear): the data is in the
buffer (it has overwritten the setup packet, so the request must have been saved before).
`USB_FC_CTRL = 0x41`; `UEP0_RX_CTRL = 0x04010000` to take the status stage.

Caveats:

- The Quarkslab post says control requests with an OUT data stage did not work in WCH's examples
  and had to be fixed by hand; the library carries the remark "does not work if != 0 ?" next to
  the place where a vendor OUT request's length is forced to 0 **[E-lib]**. Control OUT with data
  is the least proven path. Set SEL needs it, though a device may ignore the six bytes.
- A reply longer than 512 bytes is continued packet by packet; an IN data stage whose length is an
  exact multiple of 512 and shorter than `wLength` needs a zero-length packet to end **[S]**. The
  handler's "nothing more" branch arms one.
- The sequence number of endpoint 0 goes back to 0 with every setup packet **[S]**; on the
  CH32H417 the hardware does that reset **[D-H4]**.

### Descriptors a SuperSpeed device needs

From the specification **[S]**, with what the vendor firmware and the MIT firmware send
**[O]**, **[E-mit]**:

- **Device descriptor**: `bcdUSB` `0x0300` or higher (`0x0310`, `0x0320` are allowed);
  `bMaxPacketSize0` = **9**, which means 2⁹ = 512. The vendor's is
  `12 01 00 03 ff 80 55 09 86 1a 37 55 00 01 01 02 03 01` **[O]**.
- **The same device on USB 2** must report `bcdUSB` `0x0210` or higher, so that the host asks for
  the BOS descriptor there too and can tell the person that the device could be faster. The
  vendor firmware reports `0x0200` on USB 2 **[O]**; HydraUSB3's reports `0x0210`.
- **BOS descriptor** (type `0x0F`), 5 bytes of header and two capabilities, 22 bytes in all:
  - USB 2.0 Extension (capability type 2), 7 bytes: `07 10 02 xx xx xx xx`. Bit 1 of
    `bmAttributes` (link power management) must be set for a SuperSpeed device. The MIT firmware
    sends `06 00 00 00` (LPM and BESL) **[E-mit]**.
  - SuperSpeed USB (capability type 3), 10 bytes: `0A 10 03`, `bmAttributes` (bit 1 = LTM),
    `wSpeedsSupported` (bit 1 full, bit 2 high, bit 3 5 Gbit/s), `bFunctionalitySupport` (lowest
    speed at which everything works), `bU1DevExitLat` (µs, at most 10), `wU2DevExitLat` (µs, at
    most 2047). The MIT firmware sends `0A 10 03 00 0E 00 01 0A FF 07` **[E-mit]**.
  - The bootloader already serves a BOS with the Microsoft OS 2.0 platform capability **[O]**; on
    USB 3 that capability is a third entry in the same BOS.
- **Configuration descriptor**: every endpoint descriptor is followed by a **SuperSpeed Endpoint
  Companion** descriptor (type `0x30`, 6 bytes): `06 30 bMaxBurst bmAttributes wBytesPerInterval`.
  `bMaxBurst` is the burst size minus 1 (0…15). For bulk, `bmAttributes` bits 4:0 are the number
  of streams as a power of two (0 = none) and `wBytesPerInterval` is 0. `wTotalLength` counts
  them.
- **Bulk endpoints**: `wMaxPacketSize` must be exactly **1024** at SuperSpeed (512 at high speed).
- `bMaxPower` is in units of **8 mA** at SuperSpeed (2 mA on USB 2), at most 900 mA. The MIT
  firmware's `0x64` therefore claims 800 mA **[E-mit]**, **[S]**.
- There is no device qualifier and no other-speed configuration at SuperSpeed **[S]**.
- Get Status for the device has two more bits at SuperSpeed: bit 2 U1 enabled, bit 3 U2 enabled
  (bit 4 LTM) **[S]**. The examples answer `01 00` always.

## 5. Bulk endpoints

### 5.1 Buffers

- **DMA buffers must be in RAMX**, `0x20020000` upwards. The datasheet says so twice: the fast
  peripherals, USB 2 and USB 3 among them, can only reach RAMX **[D]**. RAMX is 32, 64 or 96 KiB
  depending on the chip's configuration word **[D]**; our board runs with 64 KiB
  (`0x20020000`–`0x2002FFFF`) **[O]**.
- **Alignment**: RAMX is accessed 128 bits wide **[D]**, and every example aligns USB buffers to
  **16 bytes** **[E-bsp]**, **[E-mit]**. For HSPI and DVP the datasheet states that the low 4
  address bits are fixed at 0 **[D]**; for USB it states nothing. Treat 16-byte alignment as
  required **[I]**.
- **Size**: a buffer must hold a whole burst, burst × 1,024 bytes, contiguous **[E-bsp]**. The
  NumP field is 5 bits; the specification's largest burst is 16 **[S]**. The examples use bursts
  of 3 and 4; the support package has 8 and 16 as commented-out alternatives **[E-bsp]**. The
  largest burst that works on this chip is not established.
- Our USB 2 code already keeps its buffers at fixed RAMX addresses **[O]**; the USB 3 buffers can
  be placed the same way. Endpoint 0 needs 512 bytes at SuperSpeed instead of 64.

### 5.2 OUT (commands on `0x02`)

Arming **[E-bsp]**, **[E-lib]**: write the buffer address to `UEP2_RX_DMA`; clear the control
register (keeping the sequence number); OR in ACK and NumP = the burst; send ERDY for the
endpoint with the same NumP. At start the ERDY is left out: the endpoint is simply armed.

When the host has sent something, the USBSS interrupt comes with endpoint 2, direction OUT:

- Read `UEP2_RX_CTRL`: NumP now holds how many of the allowed packets did **not** come, bits 15:0
  the length of the last packet, bit 29 whether the last packet was short.
- Packets received = armed NumP − remaining NumP, so firmware has to remember what it armed.
  Bytes = (packets − 1) × 1024 + last length if the last was short, else packets × 1024
  **[E-lib]**.
- A transfer is over when the last packet was short or NumP reached 0 **[E-lib]**. Otherwise the
  host stopped mid-burst: clear (keep the sequence number), arm the remaining NumP, send ERDY, and
  **do not** rewrite the DMA address, so the next packets follow the earlier ones **[E-bsp]**.
- While the data is processed, the library first sets the endpoint to NRDY with NumP 0, then
  processes, then clears, rewrites the DMA address, arms ACK with the full burst and sends ERDY
  **[E-lib]**. That is the flow control the specification describes: NRDY, and later ERDY when
  the device can take data again **[S]**.

For a command endpoint with commands of at most one packet, arming NumP = 1 is the simplest
correct setting **[I]**; `bMaxBurst` in the companion descriptor is then 0.

### 5.3 IN (replies on `0x82`, later a stream)

Idle state: NRDY, NumP 0 **[E-bsp]**. A host that asks gets NRDY and waits for an ERDY **[S]**.

Sending **[E-lib]**, **[E-mit]**: write the buffer address to `UEPn_TX_DMA`; clear the control
register (keeping the sequence number); OR in bit 28, "send data" (1 at bits 27:26), NumP = the
number of packets, and the length of the **last** packet in bits 10:0; send ERDY (direction IN)
with the same NumP.

When the host has taken packets, the USBSS interrupt comes with direction IN. NumP now holds how
many packets are still unsent:

- 0: the burst is gone. Clear (keep the sequence number); either arm the next burst or set NRDY.
- Not 0: the host stopped mid-burst. Clear, arm the remaining NumP again with the same last-packet
  length, and send ERDY again; the DMA address is not rewritten **[E-bsp]**, **[E-lib]**.

The MIT firmware's stream re-arms inside the interrupt: when NumP is 0 and the next four packets
are ready, it writes the new address, writes the control register whole (kept sequence number,
bit 28, "send data", 4 packets, 1,024), sends ERDY, and writes 1 to `USB_STATUS` **[E-mit]**.
FNIRSI's firmware sustains 250 MB/s on this hardware **[O]**, so the block can do it; which burst
size and which re-arming pattern that needs is not known.

Short packets and the end of a transfer **[S]**: a packet shorter than 1,024 bytes ends the
host's transfer; so does the host having received all it asked for. A 64-byte reply is one short
packet: NumP 1, length 64. A reply of exactly a multiple of 1,024 bytes ends a host read only if
the host asked for exactly that many; otherwise send a zero-length packet. The "end of burst"
mark does not end a transfer, it only makes the host wait for the next ERDY. Whether bit 28 of
`UEPn_TX_CTRL` is that mark is suggested by its name only (section 9). The Quarkslab post says
WCH's examples did not support packets shorter than the maximum and handled bursts wrongly; the
library's handling of both was worked out from logs.

How long a stream is, is the firmware's own count: the block knows only the burst it was armed
with (NumP) and a sequence number that wraps at 32. Our relay
(`firmware/application`) therefore has a count only when the host asks for one, and otherwise
runs until the host clears the stream endpoint's halt (5.4); its own counts of frames and
bursts are 32 bits that wrap, compared by their differences only.

### 5.4 Halt and clearing it

- Halting: answer 2 (STALL) in bits 27:26 of the endpoint's control register **[E-bsp]**. No
  example halts a bulk endpoint, so this is the field's definition only.
- Clear Feature (endpoint halt): the examples had this empty; the MIT firmware patched the library
  for it **[E-mit]**. What it does for the OUT endpoint: clear the control register **completely**
  (sequence number to 0), rewrite the DMA address, arm ACK with the full burst, send ERDY. For the
  IN endpoint: clear completely, rewrite the DMA address, set NRDY. The specification requires the
  sequence number to go to 0 here, and hosts send this request also to endpoints that are not
  halted (Linux does after a cancelled transfer or on `usb_clear_halt`) **[S]**.
- Set Configuration likewise sets every endpoint's sequence number to 0 **[S]**; the library
  clears all control registers completely there **[E-lib]**.

## 6. Interrupts, and doing without them

- Interrupt numbers **[D]**, **[E-bsp]**: **USBSS 20, LINK 21, USBHS 25**. With `mtvec` in
  vectored mode (address | 1) each has a jump instruction at 4 × its number: offsets `0x50`,
  `0x54`, `0x64` **[D]**, **[E-mit]**.
- Enabling in the interrupt controller (PFIC, base `0xE000E000`): write the interrupt's bit to
  `IENR[n / 32]` at `0xE000E100 + 4·(n / 32)`; disabling: the bit to `IRER` at `0xE000E180 + …`
  **[E-bsp]**. Numbers 20, 21 and 25 are all in word 0. The support package's disable routine
  raises the threshold register (`0xE000E040`) to `0x10` around the write **[E-bsp]**. Global
  enable is `mstatus` bit 3 (MIE); WCH's start-up sets `0x88` **[E-bsp]**.
- Saving registers: WCH's code uses the toolchain attribute `interrupt("WCH-Interrupt-fast")`,
  which only WCH's compiler knows. The MIT firmware, built with a stock GCC, enters its handlers
  from the vector table with a bare `jal handler; mret` and no saving of its own **[E-mit]**,
  which works only if the core saves the caller-saved registers itself. The support package has a
  switch for that hardware saving in the PFIC configuration register (`0xE000E048`, written with
  the key `0xFA050000`; bit 0 set = hardware saving off, bit 1 = nesting) **[E-bsp]**. So on this
  core hardware saving is on by default **[I]**. A Rust handler has to match whichever mode is
  on; this needs one test on the device.

**Is a polled stack feasible?** Probably yes, with conditions **[I]**:

- Everything the two handlers do is reading and writing registers, and both sources of events are
  level flags in registers (`LINK_INT_FLAG`, `USB_STATUS`) that can be read without interrupts.
  Whether the flags are set at all when their enable bits are clear is not known; the safe design
  leaves `LINK_INT_CTRL` and the enables in `USB_CONTROL` as the examples have them and keeps the
  two interrupts disabled in the PFIC only.
- Transactions do not time out on the bus: a host that got NRDY waits for ERDY, and the control
  endpoint is in flow control after a setup packet. The host's patience per control request is
  seconds (5 s on Linux and Windows for standard requests) **[S]**.
- The link does have deadlines. During training: after the Polling handshake the link waits for
  software to set P0 (`LINK_TXEQ_FLAG`), and the host's Polling timeouts are in the range of 12 ms
  (Polling.Active, Polling.Configuration, Polling.Idle) and 360 ms (Polling.LFPS) **[S]**. After
  U0: the Port Capability packet within 20 ms **[S]**. Leaving U1/U2: the LFPS handshake must be
  answered within about 2 ms **[S]**, and the examples need firmware (set P0) for it. Warm reset:
  the examples respond inside the reset, which lasts 80 to 120 ms **[S]**.
- So a main loop that polls both registers **at least once per millisecond, with no longer gap
  anywhere**, should keep the link, as long as U1 and U2 are not in use. The existing firmware's
  blocking waits (5 ms and 200 ms around the FPGA's supply, flash reads) break that and would have
  to be split up or the link interrupt kept.
- The Quarkslab post calls the USB 3 firmware "very sensitive to timing" and says that logging
  inside the handlers breaks enumeration; the support package says the same about its debug
  prints **[E-bsp]**.
- What a polled design gives up: throughput of the fast stream (the MIT firmware re-arms inside
  the interrupt to keep the host's burst going **[E-mit]**) and low-power link states.
- A middle way: enable only the LINK interrupt, with a handler that does nothing but the power
  state changes and the two packets, and poll `USB_STATUS` for endpoints **[I]**.

## 7. Falling back to USB 2

- The two blocks are separate hardware: USB 2 at `0x40009000` with pins UD+ and UD−, USB 3 at
  `0x40008000` with pins SSTXA/B and SSRXA/B **[D]**. They share the PHY's supply pins and its
  clock generation **[D]**, no data pins. Either can run without the other; the Quarkslab post
  confirms they are physically separate and that separating them in software was only a matter
  of WCH's code having assumed "USB 3 with a downgrade".
- The specification's rule **[S]**: a device starts with its SuperSpeed termination on and its
  USB 2 pull-up off; if SuperSpeed training fails it connects on USB 2; it never runs both at
  once. While on USB 2, a USB 2 bus reset is the moment to try SuperSpeed again.
- How the three examples decide:
  - WCH-derived example **[E-bsp]**: starts USB 3 and a timer of 67,000,000 system clock cycles
    (0.56 s at 120 MHz). If the link has not reported ready (`LINK_RDY_FLAG`) when it expires:
    USB 3 off, USB 2 on. `LINK_DISABLE_FLAG` does the same at once. When USB 3 does become
    ready, the timer is stopped and USB 2 is switched off for good.
  - Library **[E-lib]**: no timer. `LINK_DISABLE_FLAG` → USB 3 off → USB 2 on (or, with fallback
    off, retry USB 3 after 10 ms for ever). Its own header notes that with fallback on, pulling
    the cable also ends on USB 2 "unfortunately".
  - MIT firmware **[E-mit]**: fallback of the library off; its main loop gives up when no link
    came up within **4,000 ms** of start, stops USB 3 and starts its own polled USB 2. Once the
    link was up, it never falls back.
- Which status means failure: `LINK_DISABLE_FLAG` (the link state machine ended in SS.Disabled,
  which for a device is where a failed Polling ends **[S]**), or simply "`LINK_RDY_FLAG` never came
  within a time". `LINK_STATUS` bits 11:8 would say more if they hold the state on the CH569.
- Order of the switch **[E-bsp]**: USB 3 off (section 3.1), its interrupts off, then USB 2 on the
  way our firmware already does it **[O]**. Before starting USB 3, USB 2 must be off (its control
  register written to 0 as the examples do before USB 3, or to `0x06`, "clear all" and "reset the
  engine", which is how they switch USB 2 off).
- For us there is a consequence: the bootloader runs USB 2 before the firmware starts **[O]**. The
  firmware must take the device off USB 2 (pull-up off) before the SuperSpeed termination goes
  on. How long a host needs to notice the disconnect is not in any source; the MIT firmware waits
  100 ms **[E-mit]**.
- Coming back from USB 2 to USB 3 without unplugging: no example does it. The observed behaviour
  of FNIRSI's firmware is that a poor cable gave USB 2 and another cable USB 3 again **[O]**,
  i.e. after a replug.
- The two speeds should present the same device to the driver. The vendor's firmware does not
  (no serial number on USB 2, so Windows binds a driver separately) **[O]**; our bootloader's
  descriptors carry the serial number **[O]**, and the USB 3 descriptors should carry the same.

## 8. Pitfalls people report

- **`UEP0_DMA` reads as 0.** It can be written, but reading it back gives 0, so the buffer address
  must be kept by firmware (HydraUSB3 issue, `wch-ch56x-bsp` #3). Assume the same may hold for
  other USBSS registers until read back on the device **[I]**.
- **Timing.** Debug output inside the handlers breaks enumeration **[E-bsp]** (comments), and the
  Quarkslab post says the same.
- **Control OUT with data did not work in WCH's examples** (Quarkslab post); see section 4.
- **Short packets and bursts were wrong in WCH's examples** (Quarkslab post); the library's
  version is the corrected one, and its own comments still hedge.
- **Missed interrupts** when handlers of several peripherals are long (Quarkslab post); their fix
  was to queue the work for the main loop.
- **A lost ERDY stalls a stream.** The MIT firmware sends the ERDY again when the link reports
  ready during an armed transfer, and again whenever an armed transfer made no progress for 20 ms
  **[E-mit]**. Both are workarounds found on the DLA-16 Plus, so the stall is real there.
- **Cable and port.** With a poor cable the analyser trains to USB 2 only **[O]**. A HydraUSB3
  user reported the same of the stock firmware; the answer was cable, port and controller
  compatibility (hydrausb3_fw #23). No source names a specific host controller.
- **Polarity.** The datasheet says each pair's A and B may be wired as +/− or −/+ **[D]**, so
  polarity is handled by the PHY.
- **Plug orientation.** The chip has one SuperSpeed lane, and the analyser has a USB-C socket
  **[O]**. A USB-C socket needs either a multiplexer or works at SuperSpeed in one orientation
  only **[S]**. What the board has is not recorded; if firmware has to drive a multiplexer, no
  source says so.
- **160 MHz** system clock is known not to work with USB 3 **[E-bsp]**.
- **Low-power link states.** No source reports a problem, and none reports that U1/U2 were ever
  tested. Hosts enable U1/U2 only if the device's exit latencies in the BOS and the Set SEL values
  make it worthwhile **[S]**; Linux sends Set SEL and Set Isochronous Delay to every SuperSpeed
  device and Windows sends Set SEL **[S]** (from memory). The safest first version refuses
  low-power states, if the block lets it (section 9).
- **Host behaviour not specific to this chip** **[S]**: both systems read the BOS descriptor
  early, and a malformed one fails enumeration; Windows needs the Microsoft OS descriptors again
  on the USB 3 device to bind WinUSB by itself; Linux sends Clear Feature (endpoint halt) to
  healthy endpoints.
- **Endpoint 2's DMA registers** are in the other order than every other endpoint's
  (section 1.1).
- **On USB 2**, the same chip's controller raises an OUT event even when it answered NAK, its
  received-length register can change during handling, and the data toggle must not be set in
  advance (wch-ch56x-lib pull requests #13, #17, #18). Not USB 3, but it is the fallback path.

## 9. What could not be established

To be measured on hardware, or decided by trying:

1. Which bit of `UEPn_TX_CTRL`/`UEPn_RX_CTRL` is the completion flag, and how `USB_STATUS` bit 0
   is cleared (by rewriting the endpoint register, by writing 1, or both).
2. The meaning of `UEPn_TX_CTRL` bit 28 ("lpf"), of `UEPn_RX_CTRL` bits 28 and 31, of
   `USB_CONTROL` bits 17 and 31, of `USB_STATUS` bit 4, and of `USB_FC_CTRL` bit 16.
3. Whether flags in `LINK_INT_FLAG` and `USB_STATUS` are set when their enable bits are clear
   (decides how a polled design is set up).
4. Whether `LINK_STATUS` bits 11:8 give the link state on the CH569, and whether `LINK_CFG` bits
   16/17 allow or refuse U1/U2 there. Until then: what the block does when a host asks for U1.
5. What sends a link management packet (the write of `LMP_TX_DATA2`?), and whether the hardware
   handles any of these packets by itself.
6. Everything about the registers no example uses: `LINK_ERR_STATUS`, `LINK_ERR_CNT`,
   `LINK_HP_BUF_CTRL`, `USB_RX_LEN`, `USB_ITP_ADJ`, `LINK_ISO_DLY`, `LINK_STREAM_ID`,
   `LMP_PORT_CAP`, `TP_RX_DATA`, `UX_EXIT_TIMER`. In particular there is no known way to read
   link error counts.
7. Which USBSS registers read back what was written (`UEP0_DMA` does not).
8. Whether DMA buffers must be 16-byte aligned for USB, and the largest burst (NumP) that works.
9. Whether the DMA address really must not be rewritten when a burst is continued, and what the
   registers hold after a burst that the host abandoned.
10. Control transfers with an OUT data stage (Set SEL) end to end, and a control IN longer than
    512 bytes (sequence numbers written by firmware).
11. The real timing tolerances: how late P0 may be set after `LINK_TXEQ_FLAG`, how late the Port
    Capability packet may be written, whether a 1 ms poll holds the link on Windows and Linux
    hosts and through a hub.
12. Whether the fixed delays (20 ms off/on, 2 ms, 10 ms, 100 ms after USB 2) are needed, and how
    long the busy bit takes (the 5,000,001-turn limit says nothing in milliseconds).
13. The hand-over from our bootloader's USB 2 device to USB 3: how the host sees the disconnect,
    and whether the USB 2 block must be reset or powered down first.
14. Returning from USB 2 to USB 3 on a USB 2 bus reset.
15. Hardware register saving on interrupt entry: confirm it is on by default and that a
    `jal`/`mret` stub suffices from Rust, or switch it off and save in software.
16. The board: whether the USB-C socket has a multiplexer for the SuperSpeed lane and what drives
    it; whether both plug orientations reach SuperSpeed.
17. Whether the clock gate and power bits for the two USB blocks are at their reset values after
    our bootloader (it does not write them, so they should be).
18. Bulk streams, isochronous and interrupt endpoints, host mode, and suspend (U3) with wake-up:
    not looked at; not needed for this device.
19. The current English datasheet: only the Chinese V1.0 copy could be fetched. A newer edition
    may say more about chapter 17; the vendor repository's own issue asking for a reference
    manual was closed without one.

## Read on a device

On 2026-12-14 our firmware got a command that reads eight registers of the block and changes
nothing (`0xD8`, `dla_fw usb3`). On a DLA-32 Plus, with the firmware on USB 2 and the block
never touched by it or by our bootloader, they read **[O]**:

| Register | Value | What it says |
|---|---|---|
| `LINK_CFG` | `0x00001128` | The low byte is the `0x28` the examples write to switch the block off (PHY interface in reset, LFPS receiver off). Bits 8 and 12 are set besides; de-emphasis is bit 8 |
| `LINK_CTRL` | `0x70000013` | The low byte is the examples' "off" value `0x13`: P3 and "go disabled". Bits 30:28 are set; nothing names them |
| `LINK_INT_CTRL` | `0` | No link interrupt enabled |
| `LINK_INT_FLAG` | `0` | No flag set |
| `LINK_STATUS` | `0x00001030` | Bits 5:4 are 3: the PHY is in P3, as the CH32H417's description has it. Bits 11:8 are 0, which there would mean U0, not SS.Disabled (4); bit 12 is set. So the link state is **not** where the analogy puts it, or not valid while the block is off |
| `USB_CONTROL` | `0x80000006` | The low byte is the examples' "off" value `0x6`; bit 31 is set, the bit the hot reset handling sets and whose meaning is unknown |
| `USB_STATUS` | `0` | |
| `UEP_CFG` | `0` | No endpoint enabled |

The same day the firmware tried the link (`0xD9`, `dla_fw usb3 try`; `src/usb3_block.rs`),
polled, with both interrupts off in the interrupt controller and the enables written as the
examples have them **[O]**:

- The start sequence of section 3.1 and the per-flag actions of section 3.2 bring the link to
  U0 in 12 ms against a Windows host: flags 20 and 10 at once, 11 after 7 ms, 0 after 12 ms.
  **So the flags are set with the interrupts off in the controller, and a polled link works**
  (points 3 and 11 of the list above, for this host).
- The Port Configuration packet arrives in the same millisecond as "ready" (`USB_STATUS` bit
  1) and is answered as section 3.2 says; `USB_STATUS` bit 3 (timestamp) follows.
- Flags the examples do not enable are set all the same: 7 (entered U0), 1 (Recovery), and
  bit 16, which no source names, together with "ready".
- With the link in U0, `LINK_STATUS` read `0x109`: bit 0 (partner present), bit 3 (U0 and
  initialised, as on the CH32H417), and bit 8. Bits 11:8 would be "U1" by the analogy, read
  two seconds in and after the host had reset the link several times; what they hold on the
  CH569 is still not settled.
- With no endpoint answering, the host goes to Recovery after 624 ms, then SS.Inactive and a
  warm reset, and trains again (flags 1, 2, 13, 20, 10).
- With endpoint 0 enabled (`UEP_CFG = 0x0101`) and handled as section 4 says, a Windows host
  enumerates the device: Set Address, the descriptors, a vendor request, Set Isochronous
  Delay, **Set SEL with its six bytes of data**, Get Status, Set Configuration and Set
  Feature, in 72 ms. So control requests with data from the host work when armed as section
  4 has it (point 10 of the list, for one packet), and writing 1 to `USB_STATUS` after an
  endpoint event, as the MIT firmware does, is enough to go on (section 1.7).
- Endpoint 2 as section 5 has it, one packet each way (`UEP_CFG = 0x0505`, armed at Set
  Configuration, the host turned away while a command is handled and told when the next may
  come): commands and their 64-byte replies cross, also after the link was idle for 8 s.
  With the link up `LINK_STATUS` reads `0x109` and `LINK_CTRL` `0x1000`.
- Unclean starts, and what ended them. With the events polled, about one start in two went
  wrong in one of two ways: Recovery right after "ready" (flag 1), 12 ms later SS.Inactive
  and warm resets from the host, round after round; or the host stopped for more than a
  second in the middle of the enumeration. Neither happened any more (128 starts) with two
  changes. An endpoint's handler first makes the endpoint quiet (rewrites its control register
  without an answer), then writes 1 to `USB_STATUS` bit 0, and only then arms the endpoint
  and sends ERDY; bit 1 is written before the packet is read (section 1.7: writing 1 does
  clear bit 0). And an endpoint 0 event that carries neither a setup packet nor a status
  stage is taken as the host's data only when data is awaited; before, such an event sent
  `USB_FC_CTRL = 0x41` and armed the endpoint again, in the middle of whatever transfer was
  running. Which change cured which fault is not separated.
- A link in Recovery was never seen to return to U0: each time SS.Inactive followed 12 ms
  later. Whether the block needs something from firmware for Recovery is open.
- The loop must be quick: with 200 µs of waiting right after the port capability packet is
  written, every start fails the first way. Without the port capability packet every start
  fails too, so the block does not send it by itself.
- `LINK_CFG` `0x040`, `0x100`, `0x240` instead of `0x140` (de-emphasis −6 dB, equalisation
  off, no de-emphasis): no difference in how often a start was clean, on a short cable.
- Flags the examples do not enable can be cleared or left set: no difference seen.
- Endpoint 1 IN as section 5.3 has it, with a test pattern from a 16 KiB buffer and a
  Windows host that reads 1 MiB at a time, four reads waiting:
  - Rates: 99 MB/s with one packet per burst, 128 to 177 MB/s with two, 186 MB/s with four,
    180 to 198 MB/s with eight and sixteen. One event per burst is polled and answered; the
    time between bursts is what limits the rate.
  - This host takes **four packets and then stops the burst**: armed with 16, the event
    comes three times with 12, 8 and 4 packets unsent. With four armed the host still stops
    a burst now and then (5,233 times in one run of 512 MB, which is 131,072 bursts).
  - **NumP after a stopped burst is sometimes one too high** (once in about 100,000 stops with
    sixteen armed; with four armed it read 1 where 0 was right about 130 times in 5 GB). Continued by NumP with the
    DMA address left alone, the block sent one packet more than the burst had, from behind
    the buffer; continued by NumP with the address written, it sent one packet twice. The
    host took the packet as new both times, so the sequence number had moved on. The
    sequence number in bits 25:21 is right: packets sent = its change since the arming.
  - Open question 9: the DMA address **may** be written when a burst is continued; the
    firmware writes the address of the first packet that has not gone.
  - With the count taken from the sequence number: 2 GB and ten times 512 MB without a
    wrong word with four armed. With sixteen armed, two of about ten runs of 512 MB ended
    with the host reporting a failed transfer ("endpoint stalled" from WinUSB) at a burst
    the firmware had armed normally; not explained.
  - An ERDY sent again after 5 ms without progress does no harm while the host is away.
  - After a failed transfer the host does not use the endpoint again until it has been
    reset there (WinUSB: reset pipe, nusb's `clear_halt`), and that sends Clear Feature
    (endpoint halt) to the device. A stream still armed then must be dropped and the
    endpoint's sequence number set to 0: with that, a stream right after a failed one
    arrives whole (seen four times in a row, failed streams of 8 and 16 between good ones
    of 4). Before, every stream after a failed one failed until the link was left.
  - A stream the host stops reading (the reading program killed) is given up by the
    firmware after 2 s without a packet taken; commands are answered throughout, and the
    next stream arrives whole.
  - Since the handler runs from RAM, streams with 8 or 16 armed fail more often than
    before, often at the first burst. Not explained; four armed is what is used.
  - Polling `USB_STATUS` for the stream's endpoint up to 64 times before anything else is
    looked at: 202 MB/s with four packets (138 with two, 105 with one).
  - Where the time goes, measured by the firmware with its timer: from an event to the
    next arming 1.1 µs; from an arming to its event 8.3 µs with one packet, 12.7 µs with
    two, 18.6 µs with four. That is about 5 µs for the ERDY and the host's answer to it and
    3.4 µs for each packet. Sixteen packets in one burst would then leave at about
    270 MB/s, twelve at about 260; with the bursts cut into fours the limit is about
    210 MB/s, whatever firmware does.
  - Plugged into the computer's own port (Intel xHCI) and not through a hub (Realtek,
    `0bda:5487`), the same firmware gave 215 MB/s in place of 202. The host still takes four
    packets and stops the burst, so that is not the hub's doing.
  - With the polling and the handler in RAM (the `.data` section) and a short path for the
    usual case (the burst has gone whole: one write arms the next, then the ERDY, 0.3 to
    0.4 µs after the event): **220 to 227 MB/s** steadily with four packets, 16.7 to 17 µs from an
    arming to its event. For a time the same image gave 259 to 266 MB/s (14.6 µs), over 8 GB; an
    hour later it gave 228. What changed is not known; nothing in the firmware did.
  - Where that difference is not: about 90 measured streams in one afternoon, over five
    images, gave 219 to 262 MB/s, and each image gave both ends. The time from an arming
    to its event is steady within a stream and lies anywhere from 14.0 to 17.1 µs; it
    stays for some streams and then changes, with nothing done in between. It did not
    follow the image (with or without the short path, each alternated twice), a restart
    of the chip (12 restarts of one image: 219 to 230), a new link (20 in a row: 219 to
    231) or unplugging. `LINK_ERR_CNT` and `LINK_ERR_STATUS` read 0 after every stream,
    fast or slow. So the firmware's part is the 0.4 µs it measures, and the rest is the
    host's answer to the ERDY, which this note has no way to look into. **[I]**
  - Waiting before the next burst is armed does not help: armed 0.7, 1.0 and 1.3 µs after
    the event the cycle stayed at 16.5 to 17.4 µs, and at 1.8 µs it grew to 19 to 22.
    Quieting the endpoint and acknowledging before the arming, or arming from the
    register read back, made no difference either.
  - The host's cut after four packets is one memory page of the host's buffer (4096
    bytes). Whether the controller ends a burst where its buffer's pages meet is a guess.
    **[I]** nusb already sets WinUSB's raw I/O on the endpoint.
  - When a burst looks cut short at its event, the register is read again for up to 3 µs
    before the burst is continued. Without that, continuing at once sent a packet twice
    once in 10 GB and ended in a failed transfer more often; with it 32 GB passed without
    a wrong word, and one run ended in a failed transfer.
  - Sixteen packets armed and continued after each stop of the host reach 242 MB/s, but
    every second or third run of 512 MB ends in a failed transfer; with four armed that is
    rare. Leaving the block's registers alone at a stop and only sending the ERDY does not
    work: the event stays set, and nothing more is sent.
  - With the ERDY left out when a stopped burst is continued, the host does not come back
    by itself (only the ERDY repeated after 5 ms moves it): after a stop the endpoint is
    in flow control. Whether the stop after four packets is the host's or the block's is
    not found.
  - Armed without bit 28 of `UEP1_TX_CTRL`, the first read fails at once at the host
    ("endpoint stalled" from WinUSB), with 1, 4 or 16 packets: the bit is needed, and it is
    not what cuts a burst.
- The same firmware (0.2.0) on a MacBook's own port (Apple's xHCI, macOS, nusb), on
  2026-12-18. Until then every figure here was from the Windows host:
  - With reads of 1 MiB, four waiting, as on Windows: 110 MB/s with one packet per burst,
    189 with two, 167 with three, **219.8 with four**, the same to 0.01 s in six runs of
    1 GB, and 234 with five. From an arming to its event 13.6 µs with four packets.
  - **The size of the host's reads sets the rate.** With four packets armed: reads of 4
    packets (one burst, one page) 274 to 281 MB/s with 16 or more of them waiting; of 8
    packets 250; of 12, 268; of 16, 250; of 64, 236; of 256 and more, 219 to 222. With five
    armed, reads of one burst give 281 to 292. With four reads waiting, reads of one burst
    are slower than large ones (174 MB/s), so both have to change together. 12 GB in six
    runs with reads of one burst, four and five packets, without a wrong word.
  - So the 14.6 µs and the 17 µs seen on Windows are probably this too: what the host does
    at the end of a burst depends on where its read ends. **[I]** Why is not known. The
    driver now reads one burst at a time with 256 reads waiting (16 until 2026-12-19, see
    "Where the Mac's rate is set" below; 32 until 2026-12-23, see "A busy computer and the
    reads that wait"), on macOS only (`BURST_READS` and `READS_WAITING` in the driver's
    `boot.rs`); on Windows it was not measured again.
  - **Six packets or more in a burst do not work on this host at all.** With large reads
    the first read fails at once ("not responding", `0xe00002ed`), and the firmware sees no
    event: the host took no packet, was told again after 5 ms, and reset the endpoint.
    With reads of one burst 0.2 to 0.5 MB/s arrive. Five packets work, and the host stops
    about one burst of five in five before its end (after one, two or three packets).
    Whether the host asks for fewer packets than are armed and the block then does not
    answer, or something else, needs a firmware that arms and announces different counts.
  - The relay of the FPGA's blocks (gateware/stream, the link at 120 MHz): 197 to 200 MB/s
    with large reads, **242 to 245 MB/s** with reads of one burst, four or five packets.
    From an event to the next arming the relay takes 1.6 to 1.7 µs where the test pattern's
    short path takes 0.4: the relay has no short path yet. (One is installed since 2026-12-20;
    measured on 2026-12-23 the relay still passes 268 MB/s at most: `application/README.md`,
    "The relay's short path, measured".)
  - **Built for size, the firmware was what held the stream back** (2026-12-18, later). The
    profile both images share has `opt-level = "z"`, which the bootloader needs for its
    4 KiB. With the application alone built for speed (`opt-level = 3`, 35,080 bytes in
    place of 20,016, the bootloader's image the same byte for byte) and nothing else
    changed, on the same MacBook:

    | | built for size | built for speed |
    | --- | --- | --- |
    | test stream, bursts of 3 | up to 257 MB/s | 257 to 258 MB/s |
    | test stream, bursts of 4 | 264 to 281 MB/s | 283 to 285 MB/s |
    | test stream, bursts of 5 | 265 to 292 MB/s | 297 to 312 MB/s |
    | relay at 100 MS/s, bursts of 4 | 226 to 245 MB/s, 91 to 98 MS/s arrive | 250.0 MB/s, 100.0 MS/s arrive |

    Thirty rounds of a relay of 2 GB at 100 MS/s, test streams of 1 GB in bursts of five
    and of four, and a relay at 25 MS/s: every relay 250.0 and 62.5 MB/s with every block
    right, none dropped and none lost, every word of the 60 test streams right. Bursts of
    five ran at one of two rates, 312.3 MB/s in 20 of the 30 and 297 to 305 in the rest,
    for many streams on end. **Which of the two is the computer's doing: how busy it is.**
    With nothing else running, 16 streams in turn gave 294 to 299 MB/s; with one program
    that only keeps a processor core busy beside them, 311 to 312, with two the same and
    with four 310 to 311; stopped, 296 to 299 again. (The 20 fast rounds were those during
    which a simulation happened to run on the same computer.) So some 0.8 µs of each
    burst's 17.2 are the idle computer taking its time to answer, and a computer that is
    decoding the capture it receives is not idle. Bursts of four do not show it
    (284 MB/s either way).

    Built for size the figures moved by a tenth from one build to the next with the same
    stream code, which is what led here: 226 MB/s from one image and 250 from the next,
    three times in turn. What the relay sends at 100 MS/s is 250 MB/s of the test pattern,
    so it now carries all of it; how much more it could carry this design cannot show.
  - What sets the rate once the firmware is fast, from throwaway builds that waited a
    chosen time between a burst's event and the next arming, or armed in three writes
    worked out beforehand:
    - **The host takes a burst only at certain moments, about 3 µs apart.** An arming up to
      some point costs nothing, the next 3 µs later is the whole 3 µs slower, and one that
      falls on the edge has the host stop its bursts early (64 stops in 100,000 bursts in the
      middle, 15,000 at the edge). So earlier is not better by itself: the relay armed
      0.5 µs after the event gave 226 MB/s where 1.6 µs gave 242.
    - **A burst takes more than its packets.** A packet is 2.1 µs on the wire; from one
      burst to the next it is 11.9 µs with three packets, 14.4 with four and 16.4 or 17.2
      with five, by how busy the computer is (the firmware built for speed, nothing
      stopped). So what is not packets is
      some 6 µs a burst, and longer bursts are where more would come from.
    - **Six packets or more taken in one go still fail**, whatever is armed and whatever the
      "ready" announces (16 armed and announced work when the host's reads are of four or
      five packets, and fail when they are of six). The host has the six packets, right;
      the block reports no event and its register still shows them all unsent; the host's
      next read fails. The cable is not it: a second one gave the same figures to 1 MB/s.
      `LINK_ERR_STATUS`, `LINK_ERR_CNT` and `LINK_HP_BUF_CTRL` read `0x200`, 1 and 8 after
      good and failed streams alike, and writes of 1 to 16 to the last change nothing
      (32 and more end the stream). What happens on the wire needs an analyser for USB 3.
    - **Right at its event the block's registers are not final.** For some tens of
      nanoseconds the sequence number can still count a packet the host has refused (armed
      by that reading, the next burst left a packet out), and the buffer address written
      then is at times taken 4 bursts further on (one burst of a relay then came from the
      wrong place in the ring, once in some 100,000). The firmware's handler is past both
      before it writes; anything quicker has to read the register until two readings agree
      and must not write the address in the first 0.3 µs.
  - Four times in four minutes the analyser left USB 3 and came back on USB 2
    (gateware/stream/README.md, "The link at 120 MHz"). The computer's own record says
    more (`/usr/bin/log show` with the subsystem `com.apple.usb`: every time a device is
    enumerated or given up on a port, with the reason): the MacBook had woken from sleep
    at 13:50:39 and the analyser's cable was connected at 13:50:56; the losses were at
    13:52:29, 13:53:02, 13:54:02 and 13:54:11. Two of them the host reports as "link change
    interrupt", 3.1 s and 1.1 s after it had enumerated the analyser on USB 3: a start that
    was not clean, of the kind the firmware's README tells of under "The link comes up
    cleanly every time", from before two faults were mended. The other two it reports as "hardware connection lost",
    which is also what a `usb3 leave` looks like: there the firmware gave the link up
    (`Port::lost`), 17 s and 39 s after the start, one with nothing going on and one
    between two streams. After 13:54:20 the link came up 28 more times that day, for up to
    six minutes each and with some 400 streams, and none ended by itself. So the losses
    belong to the minutes after the cable was connected to a computer just woken; whether
    the computer's port or the analyser was unsteady then is not known, and the firmware's
    own record of those four was not read in time.
- **Where the Mac's rate is set** (2026-12-19). The same MacBook (Apple M5, its own USB-C
  port, `AppleT8142USBXHCI`, no hub, 5 Gb/s), firmware 0.2.0 built for speed, the memory's
  sample buffer (gateware/memory build 96) loaded. Not an idle computer: a fuzz loop on two
  cores and a software soak without USB ran throughout, load average 4. `usb3 stream` counts
  MiB (2^20 bytes) and `usb3 relay` MB (10^6); both are given here.
  - **The firmware alone** (the test stream, no FPGA in the path), 1 GiB each, every word
    right, reads of one burst with 32 waiting:

    | packets in a burst | 1 | 2 | 3 | 4 | 5 |
    | --- | --- | --- | --- | --- | --- |
    | MiB/s | 149.2 | 218.6 | 257.8 | 296.1 | 312.2 |
    | MB/s | 156.4 | 229.2 | 270.3 | 310.5 | 327.4 |
    | µs from one burst to the next | 6.5 | 8.9 | 11.4 | 13.2 | 15.6 |

    That is 4.4 µs for each burst and 2.25 µs for each packet in it, to within 0.2 µs. The
    packets alone would carry about 435 MiB/s; the rest is the time between a burst's end and
    the host taking the next (the ERDY and the host's answer, as on Windows above). **So what
    sets the rate is the number of packets in a burst, and this host takes five at most.**
    Bursts of 16, if they went, would give about 390 MiB/s by the same sum.
  - **The host's reads.** Of one burst each, how many wait (bursts of four, then five, MiB/s):
    1: 47 and 59; 2: 95 and 118; 4: 186 and 154; 8: 279 and 262; 16: 284 and 308 to 312; **32:
    296 and 311 to 312**; 64 and 128: the same as 32. Bursts of four gave 284.0 to 284.1 with 16 and
    296.1 to 296.3 with 32 in four rounds each, taken in turn. Larger reads with 16 waiting
    (bursts of four, then five): two bursts 250 and 312, four 250 and 273, sixteen 250 and 251,
    a MiB 220 and 235. 16 packets armed with reads of four packets 250, of five 238 to 243:
    worse than arming what is read. The driver kept 32 waiting from then (#180) until #255.
  - **What the reader does with the data** does not count: with every word checked and with
    the data thrown away the rate was the same to 0.5 MiB/s, at 16 and 32 waiting.
  - **A busy computer**: with ten programs that only keep a core busy (all ten), bursts of
    five fell to 292 MiB/s with 16 waiting (308 to 312 without them) and stayed at 311 with 32; bursts of four
    283 and 295. The relay at 100 MS/s of 32 channels (2,097,152 blocks, 2.1 GB) gave 250.0
    MB/s with every block right and none dropped either way, idle or busy. **This does not show
    that 32 reads are enough:** that relay asked for 250 MB/s only, and at its full rate a busy
    computer slows it by much more (below).
  - **Six packets or more**, once more: bursts of 6, 8 and 16 each delivered their first read
    whole and right (6,144, 8,192 and 16,384 bytes) and then failed, and a stream of four right
    after each arrived whole at 282 to 284 MiB/s. The computer's own record (`log show`,
    `com.apple.usb`) names the failure: `endpoint 0x81: status 0xe00002ed (transaction
    error): 0 bytes transferred`, then 15 waiting reads aborted. So it is the controller's
    transaction error, which this note called "not responding" above. The endpoint's
    companion announces bursts of 16 (`bMaxBurst` 15, `STREAM_BURST` in
    `src/usb3_control.rs`). From the host this is as far as it goes. A throwaway firmware is
    the next step, not installed: announce `bMaxBurst` 4, so that the host never grants more
    than five packets ahead, then arm 16 with large reads. If the block then keeps sending as
    the host's acknowledgements come in, the 4.4 µs between bursts goes and the rate is the
    packets' own; if it fails the same way, the fault is in the block's handling of a sixth
    packet in flight, not in what the host asks for.
  - **What the packed stream needs**, from the hardware soak of 2026-12-18 (13 h, 533 cycles,
    gateware/memory build 92, bursts of four, 16 reads waiting; samples "dropped" are those
    the design said it dropped, no block was lost or wrong in 4,257 relays):

    | test pattern at | needs | dropped of all samples | relays with a drop |
    | --- | --- | --- | --- |
    | 100 MS/s, 32 channels (17 GB each) | 248.6 MB/s (237.1 MiB/s) | 0.58 % | 116 of 533 |
    | 100 MS/s, 32 channels, bursts of five | 249.7 MB/s | 0.12 % | 84 of 532 |
    | 100 MS/s, 16 channels | 149.8 MB/s | 0.12 % | 10 of 532 |
    | 100 MS/s, 8 channels | 99.9 MB/s | 0.10 % | 11 of 532 |
    | 50 MS/s, 32 channels | 124.9 MB/s | 0.09 % | 16 of 532 |
    | 25 MS/s, 32 channels, trigger | 62.6 MB/s | 0.04 % | 4 of 532 |

    The pattern changes with every sample half of the time and is runs the other half, 2.49
    bytes a sample at 32 channels. The link has 310.5 MB/s in bursts of four, 1.25 times what
    it needs, and 327.4 in bursts of five. Lines that change with every sample are plain blocks
    of 250 samples of 32 channels in 1,024 bytes: 409.6 MB/s at 100 MS/s, which no burst size
    this host takes can carry; about a fifth would be dropped, and said. 16 channels of them
    need 204.8 MB/s and 8 channels 102.4, which fit.
  - **The soak's drops were episodes, not the link's rate.** 493 of the 533 relays of 32
    channels ran at 250 MB/s (the pattern's need), and the slowest at 179. Every cycle in which
    the relays of 16 or 8 channels dropped (24) had the one of 32 dropping too, though they need
    a half and a third of the rate; 75 of the 116 relays of 32 channels with a drop still
    averaged 250 MB/s; by the hour the share went from none (05:00 to 09:00) to 4 % (22:00).
    Keeping every core busy did not bring a drop today. What slowed the computer then is not
    established.
  - **Again with 32 reads waiting** (2026-12-19, 15:37 to 18:38, 72 cycles; firmware 0.2.0
    from 189b0d4, gateware/memory build 96, `dla_fw` from main `dcee192` with #180; the same
    relays as the night before, between the engine captures below; the Mac doing other
    agents' builds and tests, its CPU 31 % on average and load 3.5, at times all ten cores):

    | test pattern at | dropped of all samples | relays with a drop | the night before |
    | --- | --- | --- | --- |
    | 100 MS/s, 32 channels (17 GB each) | 0.33 % | 4 of 72 | 0.58 %, 116 of 533 |
    | 100 MS/s, 16 channels | 0 | 0 of 72 | 0.12 %, 10 of 532 |
    | 100 MS/s, 8 channels | 0 | 0 of 72 | 0.10 %, 11 of 532 |
    | 50 MS/s, 32 channels | 0 | 0 of 72 | 0.09 %, 16 of 532 |
    | 25 MS/s, 32 channels, trigger | 0 | 0 of 72 | 0.04 %, 4 of 532 |
    | 1 MS/s, 32 channels | 0 | 0 of 72 | 0 |

    No block was lost or wrong in the 432 relays, every trigger began at 2,047 and fired at
    4,096. 67 of the 72 relays of 32 channels ran at 248.7 MB/s, the slowest at 215.6; the
    four with a drop at 215.6 to 243.8.
  - **What went with the drops** (the same run; the Mac's state logged once a second: CPU per
    core, load, memory pressure, swap, compressed memory, disk, thermal level, power source,
    the five busiest processes, the USB log). The four relays with a drop were the four whose
    seconds had both: the CPU above half on average (70 % against 31 % for the other relays of
    32 channels, load 9.2 against 4.0) and another program trying to open the analyser, which
    the kernel refused while ours held it (`openGated ... already opened for exclusive access`:
    `node`, `logica` and `Electron Helper` processes of other agents' tests, 188 tries over
    the run). Of the other 68, eight had the CPU above half without such a try and thirteen a
    try without the CPU: none of them dropped. Thermal and performance warnings: none; memory
    pressure stayed normal; swapping, disk and compressed memory did not set the four apart;
    20 s on battery at 17:47 brought nothing. Four cases are few, and which of the two (or
    what the tests did besides) slows the host's reads is not established; that another
    program's open of a device in use is enough is a guess to test next, on an idle Mac.
- **A busy computer and the reads that wait** (2026-12-23, #255). The same MacBook, gateware
  build 135, firmware 0.2.0 with the short path. Each run 30 s of `usb3 relay 16384 4
  250000000 fast channels 16 period 1`, which asks for more than the relay carries, so the rate
  is what the computer takes. 15 runs, 97.7 million blocks, none lost or wrong. MB/s, two
  figures where a run was repeated:

  | Load | 32 reads waiting | 256 reads waiting |
  | --- | --- | --- |
  | idle (before and after) | 267.8, 264.3 | not run |
  | ten `yes` | 183.3, 188.1, 181.4 | 231.0, 231.2 |
  | `cargo check --workspace` into empty folders | 205.6, 206.5 | 242.3, 235.9 |
  | four `dd` with 64 MB blocks | 238.1 | 246.9 |

  - Under ten `yes` and under the build, 32 reads ran out about 2,300 times in 30 s (gaps over
    0.5 ms, 4.5 to 4.7 s together, the longest 9 and 27 ms). With 256 under ten `yes` there
    were 70 to 102 gaps over 4 ms, 0.3 to 0.6 s together.
  - **So 32 reads are not enough on a busy computer**, and the driver keeps 256 waiting on
    macOS since. More than 256 were not tried.
  - **Later (2026-12-26): real-time scheduling did help**, unlike the class for user-interactive work
    (`docs/development/benchmarks.md`, "On a busy computer"; #381).
  - **A raised priority did nothing** beyond the spread of the repeats: the reading thread with
    the quality of service "user interactive", under ten `yes`, gave 181.6 MB/s with 32 reads
    and 230.7 with 256. The code was taken out again. The comparison says nothing, though: the
    bench tool reads on its first thread, and on macOS that one has this class from the start,
    while every thread a program starts has the default one (measured 2026-12-25). It did not
    reach nusb's own thread either, on which every completion arrives first. Both have been tried
    since, below, and changed nothing.
  - **There is a second cause.** Four `dd` slow the relay with 1 gap in 30 s, and with 256
    reads under the other loads the rate stays well below idle although the gaps add up to
    about 2 % of the time. What makes each burst slower is not established; that the host's
    controller answers later under load is a guess. **256 MB/s, what 2 to 16 channels need at
    their top rates with a busy signal, was not reached under any load.**
- **Whether the driver keeps up on a busy computer** (2026-12-25, #255). The same MacBook with a DLA-32
  Plus and firmware `6601aa2`: captures through the driver into a sink that only counts (`dla_flow`), a
  dense signal from the test board on the inputs, 256 reads waiting, 12 s each at 4 channels and 10 s at
  the others. None of the 9 dropped a sample, and no stage was held back by a full queue:

  | Channels, rate | Load | MB/s | Longest between two reads | First queue, of 8 MB | Busiest stage |
  | --- | --- | --- | --- | --- | --- |
  | 4, 500 MS/s | ten busy loops | 229.4 | 3.65 ms | 1.4 | decoding, 27 % |
  | 4, 500 MS/s | four processes copying 300 MB | 229.1 | 7.42 ms | 1.0 | feeding, 40 % |
  | 4, 500 MS/s | two writers with `fsync` | 229.4 | 2.90 ms | 0.5 | feeding, 36 % |
  | 32, 50 MS/s | ten busy loops | 180.0 | 1.27 ms | 0.3 | feeding, 31 % |
  | 32, 50 MS/s | two writers with `fsync` | 180.0 | 1.39 ms | 0.2 | feeding, 29 % |
  | 16, 125 MS/s | ten busy loops | 135.2 | 1.58 ms | 0.3 | feeding, 36 % |
  | 16, 125 MS/s | two writers with `fsync` | 135.2 | 0.19 ms | 0.0 | feeding, 31 % |
  | 8, 250 MS/s | ten busy loops | 229.4 | 2.18 ms | 0.4 | feeding, 21 % |
  | 8, 250 MS/s | two writers with `fsync` | 229.4 | 0.16 ms | 0.0 | framing and decoding, 20 % |

  - **No drop in such a short capture says little.** At 4 and 8 channels the signal needs 244 and
    255 MB/s and the link gave 229, under every load. The analyser's 512 MiB of memory took the
    difference for some 35 s; a capture of 120 s at 4 channels lost 4.5 % of its samples. So
    `dla_flow` says how much longer the reading took than the signal lasted.
  - **The computer was not what held it back, but the firmware (#356).** With `28fe325` on the same
    computer minutes later, 8 channels came at 255.5 MB/s and 4 at 244.3, with no time lost, 8 also
    beside the four copying processes.
  - What was tried on the computer's side at 4 channels, with `6601aa2`, and is not in the code: 1,024
    reads waiting instead of 256 gave 229.4 MB/s; the class for user-interactive work on every thread,
    nusb's own included, 229.3; reads of 4, 16 and 64 bursts, so that fewer of them end, 200.2, 208.1
    and 202.8. In 8 s with nothing else running, 381,970 reads were finished when the driver asked about
    them and 95,278 were waited for, 6.6 s together.
- Switching USB 2 off by writing 0 to its control register alone (section 7) was **not**
  enough on this board: the device did not come back when USB 2 was started again. With
  `0x06` written while it is off, it does.

So after reset the block is in the state the examples call switched off, and the register
places and the "off" values agree with what was collected. Whether `LINK_STATUS` bits 11:8
follow the link once the block runs is still open (point 4 of the list above); this read-out
is the tool for it.

- **Who looks at the relay decides its rate** (#356, 2026-12-25, build 246, the test pattern at
  100 MS/s, bursts of 4). The image of `6601aa2` passed 217 to 229 MB/s where the one of #227
  had passed 258 on the same day. An image that counted its own steps showed why: of 68,385
  bursts none took the short path, every time because the next burst's frames were "not there".
  They were there: only a look at the HSPI block counts them, and the looks at the stream were
  left once a burst, 7.4 µs after the ready on average, for the rest of the loop, 13.0 µs each
  time (17.5 at most). The long path then took 4.1 µs from the event to the next arming, the
  short one takes 1.3 (seen on the test stream).
  - The order of the register accesses is not the reason: 13 orders were tried on the device,
    and none was faster.
  - Why the looks were left once a burst is inferred, not measured: they ended at any flag of
    the link, and a model of the chip shows the device's numbers when one flag that needs no
    answer is raised once a burst. Bit 16, which no source names, was seen standing in a
    failure's record.
  - Since `ec9a748` the looks end right after an arming, the rest of the loop is cut into four
    parts with looks before each, and the relay is looked at once more before the short path is
    given up. **The relay then passed 302 to 307 MB/s, the test stream 311.** From an arming to its
    event 11.3 µs (the test stream 11.7), from an event to the arming 1.3 µs (0.7). 941 of a
    thousand events were answered on the short path, and none waited for frames. The others are
    the bursts the host stops: in a counted relay of 65,536 bursts (291.7 MB/s) it stopped one
    7,130 times, and 901 of a thousand of the 72,666 events took the short path; about 60 of
    the others were not such a stop.
  - **So 268 MB/s was not the limit** of the relay or of the link from the FPGA (#256): the
    firmware's own loop was.

### Another transfer beside a stream

Measured on 2026-12-25 and 2026-12-26 on a DLA-32 Plus (#300): 32 channels at 10 MS/s with 5
million new values a second on the inputs, a command about every millisecond, one MacBook. The image
was a tracing one (`2c06fab`, branch `tmp/300-trace`, never merged) that keeps the last 64 changes of
what the block says and could treat the events in four ways. Each way ran 30 times, and all 120
runs broke:

| What the firmware did | Broke first: `0x02` / `0x81` | Commands until the break |
|---|---|---|
| as usual | 12 / 18 | 238, one break in 8 |
| left the other endpoints' events standing for 200 µs | 6 / 24 | one in 8 or 9 |
| wrote nothing for them until the burst had gone, 40 µs at most | 14 / 16 | 566, one in 19 |
| left the stream's own event standing for 40 µs | 11 / 19 | about 360, one in 12 |

The runs were not independent of each other (the test tool makes the same pauses in each), so a
difference of two times says little. In the second row 10 streams were dead long before the tool
noticed. Those runs sent 3,699 of its 3,914 commands, nearly all beside a stream that no longer ran,
so the raw count looks like a cure and is none.

There are two faults:

- **`0x81`: the computer's acknowledgements are lost.** The endpoint stays armed, not halted, with no
  event and no new link error, and its count of packets no longer moves. In 20 of the 30 breaks with
  one packet left the computer had received all four.
- **`0x02`: the command is lost.** The firmware never sees it, and the stream runs on.

**Seen:** no write of the firmware's for the command causes the first fault. In the 26 traces that show
the command, the last packet was counted 1.5 µs or more before the command's event was seen, and the
first write for it came 2.7 to 54 µs after the event. Not every command that meets a burst breaks it:
18 that were seen within 12 µs of an arming did no harm in the first row.

**[I]** So the block itself loses what the computer sends when transfers of two endpoints meet.
The computer's side is not excluded: only one was used, and nobody looked at the link itself.

**The rule that follows: no transfer to the analyser while the stream is asked for,** on no endpoint,
endpoint 0 included. 21,501 commands sent while it was not asked for broke nothing. How the driver
keeps to it is in
[packed-stream.md](../devices/fnirsi-dla/docs/packed-stream.md#no-transfer-while-the-stream-is-asked-for).

**A repair in the firmware was considered and dropped.** It could set the sequence number of the stuck
burst one packet further and try again. It cannot know which packets the computer has, so it could
lose or repeat one without a word, which is worse than a break that is reported. It also does nothing
for a lost command: at best one break in about 20 commands would be left.

**To take this up again** it would need a recording of the link by a USB 3 protocol analyser, or a word
of the chip's maker on transfers of two endpoints that meet, and the same runs on another computer.

### How fast it could be, and what HydraUSB3 does

Written on 2027-01-02 for [#532](https://github.com/felix-homelab/logica/issues/532), without a
device. Every number says whether it was measured, calculated or comes from the emulator. MB is a
million bytes.

**Two units were mixed up.** `dla_fw usb3 stream` counted in units of 1,048,576 bytes and called them
MB until this note; `usb3 relay` always counted in millions. So the test stream's 311.5 of 2026-12-25
is 326.6 MB/s, and the 312 once measured with bursts of five is 327.4 MB/s, which is what the formula
below gives. The relay's 302 to 307 MB/s were right. Rates of `usb3 stream` noted before
2027-01-02 are in MiB/s, also where they say MB/s.

**What HydraUSB3's 336.6 MB/s measures** (read in their code and README):

- From the device to the computer: 100 reads of 8 MiB with libusb, one after the other, on Windows 10.
  Their README says more than 330 MB/s, depending on the computer.
- Nothing fills the buffer: the same 4 KiB are sent again and again, and the computer does not check
  them. Their test that does check, 4 KiB there and back, gives 53 to 55 MB/s.
- Bursts of 4 packets, like ours. The descriptor announces exactly 4, where ours announces 16. They
  went back to 4 in August 2022 because 8 and more had "issue on some PC"; here 6 and more fail.
- After a burst they write the address, the control register and the "ready", and nothing else. We also
  wait for the register to be steady, acknowledge the event in the order that loses none, and count.

A burst takes 12.17 µs there and 12.54 µs in our test stream (calculated from the rates): 3 %. How
much of that is the other computer cannot be told from the numbers. Their firmware has no relay, so
336.6 MB/s is not a rate anybody has seen with data that comes from somewhere.

**Where the time of a burst goes** (calculated from measured rates):

| | Fixed part | Each packet |
|---|---|---|
| Test stream, bursts of 1 to 5, 2026-12-19 | 4.40 µs | 2.24 µs |
| Test stream, bursts of 4, 2026-12-25 | 3.56 µs | the same, assumed |
| Relay, 302 to 307 MB/s, 2026-12-25 | 4.35 to 4.57 µs | the same, assumed |
| Relay that counted, 291.7 MB/s, 2026-12-25 | 5.06 µs | the same, assumed |
| HydraUSB3 | 3.19 µs | the same, assumed |

In the run that counted, the host stopped 7,130 of 65,536 bursts before their end. A stop costs about
7 to 8 µs (calculated), so stops took about 18 MB/s of that run: more than any other single item.

**What could make the relay faster:**

| Candidate | Expected for the relay | Memory | Risk | State |
|---|---|---|---|---|
| Work the next burst out before this one ends, and look at nothing else near its end | 320 to 327 MB/s in bursts of 4 (calculated) | 744 bytes of image, with the settings below | an arming at another moment may meet more stops | built: `quick-relay` |
| Bursts of 5 | 316 to 324 MB/s alone, 332 to 341 with the above (calculated, for stops at 11 and 5 %) | the ring uses 45 of its 48 slots | on 2026-12-20, with an older loop, one burst in five was stopped and it was slower | needs no new image |
| Announce the burst that is used, as HydraUSB3 does | unknown; fewer stops if the host plans by it | none | the computer has to see the device anew | built: `announces-4`, `announces-5` |
| Arm at a better moment (`LOGICA_RELAY_ARM`) | unknown; stops depend on it | none | none | needs no new image |
| A shorter wait when a burst was stopped | about 2 µs for each stop (calculated) | none | a packet sent twice, seen once in 10 GB | not built |
| Bursts of 6 and more | - | - | they fail here, and 8 and more failed for HydraUSB3 | excluded |
| Two buffers in turn | - | - | an endpoint has one set of registers; two stream endpoints would meet, which breaks the stream (above) | not built |
| Larger or more reads on the computer | none on macOS (measured before) | none | none | not measured on Windows with today's firmware |

**`quick-relay` in the emulator:** the next "ready" comes 0.84 µs after a burst's end, where it is
1.89 µs without.

| Run | Without | With |
|---|---|---|
| Relay, bursts of 4 | 267 MB/s | 286 MB/s |
| Relay, bursts of 5 | 291 MB/s | 308 MB/s |
| Frames that come at 256 MB/s | 256 MB/s | 256 MB/s |
| Beside commands all the time | 229 MB/s | 224 MB/s |

No burst had a wrong packet. A damaged frame, outputs set beside the relay, a slow computer and one
that is gone ended as they do without. The emulator's host takes 13.3 µs for every burst of 4 whenever
it is armed, so its rates are lower than the analyser's and only the microsecond counts. Arming later
by 1 µs once cost 0.76 µs a burst on the analyser (measured on 2026-12-23), which gives the 320 to
327 MB/s above.

**What the emulator cannot show:** whether the host stops more or fewer bursts, whether the event is
really cleared when it is acknowledged before the wait, and what the announced burst changes. If the
event is not cleared, no packet is lost: it is taken for a repeated one, and the count of events that
met in `usb3 last` grows with every burst.

#### The plan for the analyser

Not run. It needs one installation, with the maintainer's yes for that image; going back to the old
one is a second. Same Mac, port and cable throughout, the pattern design of build 246 loaded.

1. **The image that is installed, before anything is changed:** `dla_fw usb3 relay 262144 4 100000000
   counted` and `dla_fw usb3 stream 1024 4`, ten times each. Use the `dla_fw` of this change for both
   images, for the unit.
2. **The new image with nothing switched on:** the same. It must not be slower than step 1 by more than
   the spread of the runs.
3. **Settings in turn, ten rounds,** so that a drift of the computer meets all alike. Each round: relay
   with 4 and with 5, with `usb3 behaviour usual` and with `usb3 behaviour quick-relay`. After each
   run note the rate, the stops and the share on the short path.
4. **The moment of arming:** `LOGICA_RELAY_ARM` from 3 to 20 with `quick-relay`, three runs each, with
   the better burst of step 3.
5. **The announced burst:** `usb3 behaviour quick-relay announces-5`, then `usb3 leave` and `usb3
   stay`, and step 3's runs with 5; the same with `announces-4` and 4.
6. **A busy computer:** the best setting and `usual`, ten rounds with ten `yes > /dev/null` running.
7. **Use:** with the best setting, a capture of 10 minutes at the highest stock rate; outputs changed
   during it with the reads taken back; stopped and started 50 times without replugging; the program
   frozen for 1 s and for 10 s. Outputs off at the end.

**It passes when** every block of every run is right and none is lost; the relay's median is above that
of `usual` by more than the spread, idle and busy; no run is below 280 MB/s; the events that met do not
grow with the bursts; and step 7 ends as with `usual`. One wrong or repeated block ends the trial.

## Provenance

All sources were opened on 2026-12-14, but for the speed test's on 2027-01-02. Nothing was copied, translated or ported: register and bit
names, addresses, constants the hardware demands and the order of steps were taken as facts and
written in our own words.

### Sources opened

| Source | Licence | What was taken |
|---|---|---|
| Our repository: `firmware/application/README.md`, `src/ch569.rs`, `src/usb2.rs`, `PROVENANCE.md`; `firmware/README.md`; `firmware/bootloader/README.md` and `PROVENANCE.md` (single lines); `docs/development/clean-room.md`; `devices/fnirsi-dla/docs/hardware.md` and `mcu-firmware.md` (the USB lines) | Apache-2.0, ours | What already runs (clock, safe access, USB 2 block, RAMX buffers), the board's RAMX size, the USB-C socket, the vendor firmware's descriptors and request table as the maintainer wrote them down, observed link behaviour |
| `megabyte1024/fnirsi-dla-firmware`, local clone at commit `bfe8fa8` (2026-12-06): `mcu/src/usb3.c`, `usb3.h`, `usb3_descriptors.c`, `system.c`, `interrupts.c`, `vectors.S`, `ch569_regs.h`, `port/*.h`, `stall_watch.c`, parts of `app.c`, `app_protocol.c/.h`, `data_path.h`, `sample_offer.c/.h`, `link/dla16_app.ld`, `third_party/README.md`, the patch file | MIT (`LICENSE`, SPDX headers) | How a firmware on this board uses the block: the 100 ms wait, the 4 s give-up, burst sizes, descriptors, the clear-halt handling, the stream's re-arming, the ERDY repeats, the bare interrupt stubs |
| `hydrausb3/wch-ch56x-bsp`, commit `8ac96dfeb1dca2775045f42f58f5e1805466fc58` (2024-03-04): `drv/CH56xSFR.h`, `rvmsis/core_riscv.h`, `drv/CH56x_clk.c`, `CH56x_sys.c`, `CH56x_pwr.c`, `CH56x_bsp.c` (parts), `ld/Link.ld` and `startup/startup_CH56x.S` (searched), `usb/usb_devbulk/CH56x_usb30_devbulk.c`, `CH56x_usb30_devbulk_LIB.h`, `CH56x_usb30_devbulk.h`, `CH56x_usb20_devbulk.c` (init only), `README.md` | Apache-2.0 (`LICENSE`; SPDX headers; copyright WCH and the HydraUSB3 author) | The register map and names, bit constants, helper semantics, the start and stop sequences, the link and endpoint handlers, the 0.56 s timer, interrupt numbers, the PFIC layout |
| `hydrausb3/wch-ch56x-lib`, commit `3b056b5246eba7e6a20af828d0284a59e3799883` (2025-02-24): `src/wch-ch56x-lib/usb/usb30.c`, `usb30.h`, `usb30_utils.h`, `usb20.c` (init, reset and suspend parts), `docs/USB30.md`, `README.md` (searched), one test's `main.c` (init order) | Apache-2.0 (`LICENSE`; copyright WCH, the HydraUSB3 author, Quarkslab) | The corrected burst and short-packet handling, bit 29 of the OUT status, the fallback on SS.Disabled, the endpoint limit, Set Configuration handling |
| HydraUSB3's speed test, opened on 2027-01-02 as the maintainer allowed that day: `hydrausb3/hydrausb3_host`, commit `cd31dfc9d1a5a29f8c25f46c7a5788553c4611cd` (2023-10-29): `HydraUSB3_USB_benchmark/HydraUSB3_USB_benchmark.c` and `README.md`, `libusb_portable/libusb_portable.c` (the read and speed functions). `hydrausb3/hydrausb3_fw`, commit `88879fa5ff84627e43722ddcd73f83cf00c3581d` (2023-04-25): `HydraUSB3_USB/README.md`, `User/Main.c`, `User/usb_cmd.c`, and the message of commit `84245d7`. `wch-ch56x-bsp` and `wch-ch56x-lib` at the commits above: also `usb/usb_devbulk/CH56x_usb_devbulk_desc_cmd.c` and parts of `tests/scripts/test_speedtest.py` | Apache-2.0 (SPDX headers or the repository's `LICENSE`; no file had WCH's restricting header) | What the 336.6 MB/s measures: direction, size of the reads, burst and announced burst, that nothing fills or checks the buffer, and which registers are written after a burst |
| WCH, CH569/CH565 datasheet V1.0 (Chinese), fetched as a PDF from a distributor's mirror (`dfsimg2.hqewimg.com/…/wKhk7l_0BqaAYDysABZLe6afb5U092.pdf`); text extracted locally | Vendor datasheet, no licence; read for facts | Chapter 17 (that USBSS is not documented), the base address, RAMX and the DMA rule, the clock tree and its registers, sleep and power registers, the interrupt table, pins, supply currents |
| `ch32-rs/ch32-data`, commit `066350b833a406cecc7064eaa3940f0b9c799d78` (2026-12-10): `data/registers/usbss_h4.yaml`, `data/peripherals/H4_USBSS.yaml`, `data/chips/CH569.yaml`, `data/interrupts/CH56X.yaml`, `README.md` | MIT or Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`, README) | The CH32H417's documented meanings of the link registers' bits, used as an analogy; that `CH569.yaml` has no peripherals yet; the interrupt numbers |
| GitHub issue and pull request texts (through the public API): `hydrausb3/wch-ch56x-bsp` #3; `hydrausb3/hydrausb3_fw` #23; `hydrausb3/wch-ch56x-lib` #5, #18 (and the titles of #13, #17); `openwch/ch569` #6; `HydraDancer/hydradancer_fw` #3 (title) | Discussion text | `UEP0_DMA` reads 0; the "enumerates as USB 2" report; the USB 2 pitfalls; that there is no reference manual |
| Quarkslab blog, "Hydradancer, faster USB emulation for Facedancer" (`blog.quarkslab.com/hydradancer-faster-usb-emulation-for-facedancer.html`), read through a summarising fetch | Blog post | That the open USB 3 code comes from reverse engineering; the list of problems in WCH's examples; the endpoint limit; that the two USB blocks are separate |
| `openwch/ch569`, commit `0424d2968d1f9802e91b9cc4b72bad75f82b342b` (2024-02-01): **only** the file list, the two README files, `Datasheet/README.md`, and the first 14 lines (the header comment) of seven files, to find the licence | No licence file; GitHub reports none; headers say "This software (modified or not) and binary are used for microcontroller manufactured by Nanjing Qinheng Microelectronics" | The licence finding, and that the USB 3 device examples link a binary library. No code was read |
| Web searches (four), without any personal or project name | — | Pointers to the sources above |

The USB 3 specification itself was not opened; statements marked **[S]** are from memory.

### Sources deliberately not opened

| Source | Why |
|---|---|
| The code of `openwch/ch569` (WCH's EVT examples: `CH56x_usb30.c`, `CH56xusb30_LIB.h`, the USB 3 host examples and the rest) | No licence; the header's permission is limited to use on WCH's chips. Not read, licence. Earlier copies of the same files, relicensed Apache-2.0 with WCH's copyright, were read in the HydraUSB3 repositories instead |
| `libCH56x_USB30_device_lib.a`, `lib569_HOST_lib.a` and the other `.a` files, `USB3.0TestDemo.zip` | Vendor binaries |
| `hydrausb3/grehack22` (the slides of the reverse-engineering talk) | No licence stated, and by its title it shows the analysis of WCH's binary; our rule excludes disassembly |
| `ch32-rs/ch32-rs`, `svd/fixed/ch56x.svd`, and the `ch56x` crate generated from it | No licence in the repository; its own notes say the files come from the vendor's IDE without licence information. Not read, licence |
| The CH32H417 reference manual itself | Not found by search; its content was used only as the `ch32-data` files restate it |
| libsigrok, sigrok, PulseView, DSView and any driver for this analyser in them | GPL; forbidden by the project's rule |
| FNIRSI's firmware, DLA_Logic, and any dump or disassembly | Vendor software; an assistant does not study it. Only what the maintainer wrote down in the repository was used |
| The HydraUSB3 Discord thread linked from issue #3 | Not publicly readable |
| The current English `CH569DS1.PDF` on WCH's site | Could not be fetched (the download page needs a browser). To be read by the maintainer |
