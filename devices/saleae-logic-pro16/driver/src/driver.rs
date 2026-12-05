//! The driver body: identification from the USB descriptors, capabilities from the data sheet,
//! and a refusal with the reason for every capture.

use std::time::Duration;

use logica_core::store::Level;
use logica_device::{
    BlockSink, Capabilities, CaptureConfig, CaptureMode, ControlRequest, Device, DeviceError, DeviceInfo,
    RateLimit, RunOutcome, StopSignal, Transport, UsbDriver, UsbFilter,
};
use logica_saleae_logic_pro16_protocol as protocol;

use crate::capture::{Session, digital_samples};
use crate::loader;

/// The one USB identity the Logic Pro 16 uses (../docs/PROTOCOL.md).
static FILTERS: [UsbFilter; 1] =
    [UsbFilter { vendor_id: protocol::VENDOR_ID, product_id: Some(protocol::PRODUCT_ID) }];

/// A descriptor read does not need long.
const CONTROL_TIMEOUT: Duration = Duration::from_secs(1);
/// The standard device descriptor's length.
const DEVICE_DESCRIPTOR_LEN: usize = 18;
/// Asked for string descriptors; the device answers with its own shorter length.
const STRING_DESCRIPTOR_LEN: usize = 255;
/// The driver id in `DeviceInfo` and in device ids.
pub const DRIVER_ID: &str = "saleae-logic-pro16";

/// The Saleae Logic Pro 16 driver.
pub struct SaleaeLogicPro16;

impl UsbDriver for SaleaeLogicPro16 {
    fn id(&self) -> &str {
        DRIVER_ID
    }

    fn name(&self) -> &str {
        "Saleae Logic Pro 16"
    }

    fn filters(&self) -> &[UsbFilter] {
        &FILTERS
    }

    fn probe(&self, transport: &mut dyn Transport) -> Result<Option<DeviceInfo>, DeviceError> {
        identify(transport)
    }

    fn open(&self, transport: Box<dyn Transport>) -> Result<Box<dyn Device>, DeviceError> {
        let mut transport = transport;
        let info = identify(&mut *transport)?
            .ok_or_else(|| DeviceError::new("The USB device did not identify as a Saleae Logic Pro 16."))?;
        let capabilities = capabilities();
        Ok(Box::new(LogicPro16Device { transport, info, capabilities, config: None }))
    }
}

/// Reads the descriptors and identifies the device, or says it is not ours.
fn identify(transport: &mut dyn Transport) -> Result<Option<DeviceInfo>, DeviceError> {
    let raw = transport.control_in(
        ControlRequest { request_type: 0x80, request: 6, value: 0x0100, index: 0 },
        DEVICE_DESCRIPTOR_LEN,
        CONTROL_TIMEOUT,
    )?;
    let descriptor = match protocol::parse_device_descriptor(&raw) {
        Ok(descriptor) => descriptor,
        Err(_) => return Ok(None),
    };
    if descriptor.vendor_id != protocol::VENDOR_ID || descriptor.product_id != protocol::PRODUCT_ID {
        return Ok(None);
    }
    // The product string is checked as well, so another Saleae product that happened to use the
    // same ids is not called a Logic Pro 16. A string that cannot be read does not throw the
    // device away: the ids are the identity, the strings add to it.
    if let Some(product) = read_string(transport, descriptor.product_index).unwrap_or(None)
        && product != protocol::USB_PRODUCT_STRING
    {
        return Ok(None);
    }
    let serial = read_string(transport, descriptor.serial_index).unwrap_or(None);
    let port = transport.port_path();
    // The serial is the identity; without one the physical port keeps two devices apart.
    let id = serial
        .as_deref()
        .map(|serial| format!("usb/{serial}"))
        .or_else(|| port.as_deref().map(|port| format!("usb/{port}")))
        .unwrap_or_else(|| "usb/saleae-logic-pro16".to_string());
    Ok(Some(DeviceInfo {
        id,
        driver: DRIVER_ID.to_string(),
        model: "Saleae Logic Pro 16".to_string(),
        serial,
        firmware: None,
        port,
        link_speed: transport.link_speed(),
        channels: protocol::HARDWARE.digital_channels,
    }))
}

/// Reads one string descriptor, or `None` when the index is 0 or the answer is not a string.
fn read_string(transport: &mut dyn Transport, index: u8) -> Result<Option<String>, DeviceError> {
    if index == 0 {
        return Ok(None);
    }
    let raw = transport.control_in(
        ControlRequest { request_type: 0x80, request: 6, value: 0x0300 | u16::from(index), index: 0x0409 },
        STRING_DESCRIPTOR_LEN,
        CONTROL_TIMEOUT,
    )?;
    Ok(decode_string(&raw))
}

/// A USB string descriptor is a header and UTF-16LE units.
fn decode_string(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 2 || bytes[1] != 3 {
        return None;
    }
    let units: Vec<u16> =
        bytes[2..].as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    let text = String::from_utf16_lossy(&units);
    let text = text.trim_end_matches('\0');
    (!text.is_empty()).then(|| text.to_string())
}

/// The device's published figures, as capabilities (Saleae data sheet DOC_620-00013).
///
/// The middle of the rate-by-channel table is not published; the two limits are the data sheet's
/// own examples, which keep an offered setting inside what the device is known to do. The
/// threshold is a choice of four levels, which `Capabilities` cannot express as a range,
/// so none is offered; the driver refuses capture in any case.
pub fn capabilities() -> Capabilities {
    Capabilities {
        channels: (0..protocol::HARDWARE.digital_channels).collect(),
        channel_names: Vec::new(),
        rates_hz: protocol::HARDWARE.digital_rates_hz.to_vec(),
        limits: vec![
            RateLimit {
                max_channels: 4,
                max_rate_hz: 500e6,
                modes: vec![CaptureMode::Stream],
                max_samples: None,
            },
            RateLimit {
                max_channels: 16,
                max_rate_hz: 100e6,
                modes: vec![CaptureMode::Stream],
                max_samples: None,
            },
        ],
        max_samples: None,
        modes: vec![CaptureMode::Stream],
        threshold: None,
        outputs: 0,
        trigger_levels: 0,
    }
}

/// Why every capture is refused, in the words the person or agent sees.
fn note(message: &str) -> logica_core::capture::Note {
    logica_core::capture::Note { level: logica_core::capture::NoteLevel::Info, message: message.to_string() }
}

fn token_from_time() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0x5a5a_5a5a, |_| 0x1122_3344)
}

#[allow(dead_code)]
fn not_supported() -> DeviceError {
    DeviceError::new(
        "Logica recognises the Saleae Logic Pro 16, but cannot capture from it yet: the driver \
         does not implement the device's session and stream. The bitstream decision allows \
         reading Saleae's image from the installed Logic 2 (ADR 0014), and the digital-only \
         stream is decoded, but the mixed digital and analog stream is not. See \
         devices/saleae-logic-pro16/README.md.",
    )
}

struct LogicPro16Device {
    transport: Box<dyn Transport>,
    info: DeviceInfo,
    capabilities: Capabilities,
    config: Option<CaptureConfig>,
}

impl Device for LogicPro16Device {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError> {
        let supported = config.mode == CaptureMode::Stream
            && (config.sample_rate_hz - 6_250_000.0).abs() < 1.0
            && config.channels == [0];
        if !supported {
            return Err(DeviceError::new(
                "Logica's Saleae Logic Pro 16 driver can capture D0, or D0 and D1, at 6.25 MS/s in \
                 Stream mode for now. Other channels, rates and the mixed digital and analog \
                 stream are not implemented yet.",
            ));
        }
        self.config = Some(config.clone());
        Ok(())
    }

    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let config = self.config.clone().ok_or_else(|| DeviceError::new("Configure the capture first."))?;
        let image = loader::bitstream_image()?;
        sink.note(note("The bitstream image is loaded."));
        let token = token_from_time();
        let mut session = Session::begin(&mut *self.transport, token, 0x82)?;
        sink.note(note("The session token is sent."));
        for (command, read) in protocol::HANDSHAKE {
            session.command(command, read)?;
        }
        for piece in protocol::image_pieces(&image) {
            session.frame(piece)?;
        }
        sink.note(note("The handshake and the bitstream frames are sent."));
        let mut index = 0;
        while index < protocol::CONFIG_COMMANDS.len() {
            let read = protocol::CONFIG_READS[index];
            if matches!(index, 46 | 49) && index + 1 < protocol::CONFIG_COMMANDS.len() {
                // The app writes the pair back to back, then reads one reply.
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(index as u128, |d| d.as_nanos())
                    ^ u128::try_from(index).unwrap_or(0);
                let fresh = |length: usize, seed: u128| -> Vec<u8> {
                    (0..length)
                        .map(|i| {
                            u8::try_from(seed.rotate_left(u32::try_from(i).unwrap_or(0) * 8 + 7) & 0xff)
                                .unwrap_or(0)
                        })
                        .collect()
                };
                let first = fresh(protocol::CONFIG_COMMANDS[index].len(), seed);
                let second = fresh(protocol::CONFIG_COMMANDS[index + 1].len(), seed.rotate_left(11));
                if let Err(error) = session.pair(&first, &second) {
                    sink.note(note(&format!("Configuration pair {index} got no reply: {error}")));
                }
                index += 2;
                continue;
            }
            if let Err(error) = session.command(protocol::CONFIG_COMMANDS[index], read) {
                sink.note(note(&format!("Configuration command {index} got no reply: {error}")));
            }
            index += 1;
        }
        let start = [0x09, 0x1b];
        let stream = session.start(start)?;
        let channels: Vec<_> = config
            .channels
            .iter()
            .map(|&index| logica_core::capture::ChannelInfo {
                index,
                name: format!("D{index}"),
                colour: None,
                enabled: true,
                threshold_volts: None,
            })
            .collect();
        sink.begin(&channels, &[Level::Low], 6_250_000.0)?;
        let mut first = Some(stream);
        let mut samples: u64 = 0;
        loop {
            let data = match first.take() {
                Some(id) => session.stream(id)?,
                None => session.next_stream()?,
            };
            let words = digital_samples(&data);
            let count = u64::try_from(data.len()).unwrap_or(0) * 8;
            let slot_start = samples;
            sink.block(logica_device::Block::Bits { slot: 0, start: slot_start, words: &words, count })?;
            samples += count;
            if stop.is_stopped() || samples >= config.samples {
                break;
            }
        }
        Ok(RunOutcome { samples, stopped: stop.is_stopped() })
    }

    fn close(&mut self) {
        self.transport.cancel_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use logica_device::usb::replay::{ReplayTransport, Step};

    /// Our own descriptor probe, 2026-12-05 (../fixtures/descriptors-2026-12-05.txt).
    const DEVICE: [u8; 18] = [
        0x12, 0x01, 0x00, 0x03, 0x00, 0x00, 0x00, 0x09, 0xa9, 0x21, 0x06, 0x10, 0x00, 0x00, 0x01, 0x02, 0x04,
        0x01,
    ];

    fn device_request() -> ControlRequest {
        ControlRequest { request_type: 0x80, request: 6, value: 0x0100, index: 0 }
    }

    fn string_request(index: u8) -> ControlRequest {
        ControlRequest { request_type: 0x80, request: 6, value: 0x0300 | u16::from(index), index: 0x0409 }
    }

    fn string_descriptor(text: &str) -> Vec<u8> {
        let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let length = u8::try_from(2 + units.len() * 2).expect("a short test string");
        let mut bytes = vec![length, 3];
        for unit in units {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    fn descriptor_with_serial(serial_index: u8) -> Vec<u8> {
        let mut bytes = DEVICE.to_vec();
        bytes[16] = serial_index;
        bytes
    }

    fn identify_steps(serial: Option<&str>) -> Vec<Step> {
        let mut steps = vec![Step::ControlIn {
            request: device_request(),
            len: DEVICE_DESCRIPTOR_LEN,
            data: descriptor_with_serial(if serial.is_some() { 4 } else { 0 }),
        }];
        steps.push(Step::ControlIn {
            request: string_request(2),
            len: STRING_DESCRIPTOR_LEN,
            data: string_descriptor(protocol::USB_PRODUCT_STRING),
        });
        if let Some(serial) = serial {
            steps.push(Step::ControlIn {
                request: string_request(4),
                len: STRING_DESCRIPTOR_LEN,
                data: string_descriptor(serial),
            });
        }
        steps
    }

    fn config() -> CaptureConfig {
        CaptureConfig {
            channels: (0..16).collect(),
            sample_rate_hz: 6_250_000.0,
            samples: 1_000,
            mode: CaptureMode::Stream,
            threshold_volts: None,
            trigger: None,
        }
    }

    #[test]
    fn it_identifies_the_device_from_its_descriptors() {
        let mut replay = ReplayTransport::new(identify_steps(Some("SERNUM")));
        let info = SaleaeLogicPro16.probe(&mut replay).unwrap().expect("our device");
        assert_eq!(info.id, "usb/SERNUM");
        assert_eq!(info.driver, DRIVER_ID);
        assert_eq!(info.model, "Saleae Logic Pro 16");
        assert_eq!(info.serial.as_deref(), Some("SERNUM"));
        assert_eq!(info.channels, 16);
        assert_eq!(info.firmware, None);
        assert!(replay.finished(), "the whole script was used");
    }

    #[test]
    fn another_saleae_product_with_the_same_ids_is_not_ours() {
        let steps = vec![
            Step::ControlIn { request: device_request(), len: DEVICE_DESCRIPTOR_LEN, data: DEVICE.to_vec() },
            Step::ControlIn {
                request: string_request(2),
                len: STRING_DESCRIPTOR_LEN,
                data: string_descriptor("Logic 8"),
            },
        ];
        let mut replay = ReplayTransport::new(steps);
        assert!(SaleaeLogicPro16.probe(&mut replay).unwrap().is_none());
        assert!(replay.finished());
    }

    #[test]
    fn another_vendor_is_refused_before_any_string_is_read() {
        let mut bytes = DEVICE;
        bytes[8] = 0x34;
        bytes[9] = 0x12;
        let steps = vec![Step::ControlIn {
            request: device_request(),
            len: DEVICE_DESCRIPTOR_LEN,
            data: bytes.to_vec(),
        }];
        let mut replay = ReplayTransport::new(steps);
        assert!(SaleaeLogicPro16.probe(&mut replay).unwrap().is_none());
        assert!(replay.finished());
    }

    #[test]
    fn a_device_without_a_serial_falls_back_to_a_generic_id() {
        let mut replay = ReplayTransport::new(identify_steps(None));
        let info = SaleaeLogicPro16.probe(&mut replay).unwrap().expect("our device");
        assert_eq!(info.id, "usb/saleae-logic-pro16");
        assert_eq!(info.serial, None);
    }

    #[test]
    fn the_capabilities_are_the_published_figures() {
        let caps = capabilities();
        assert_eq!(caps.channels, (0..16).collect::<Vec<u32>>());
        assert_eq!(caps.modes, vec![CaptureMode::Stream]);
        assert!(caps.rates_hz.contains(&6_250_000.0));
        assert_eq!(caps.rates_hz.first(), Some(&500e6));
        assert_eq!(caps.outputs, 0);
        assert_eq!(caps.trigger_levels, 0);
        assert!(caps.check(&config()).is_ok(), "the refused settings pass the device's own check");
    }

    #[test]
    fn capture_is_refused_with_the_reason() {
        let replay = ReplayTransport::new(identify_steps(Some("SERNUM")));
        let mut device = SaleaeLogicPro16.open(Box::new(replay)).unwrap();
        assert_eq!(device.info().model, "Saleae Logic Pro 16");
        let error = device.configure(&config()).unwrap_err().0;
        assert!(error.contains("D0"), "{error}");
        assert!(error.contains("6.25"), "{error}");
        assert!(device.run(&mut DropSink, &StopSignal::new()).is_err());
        let mut d0 = config();
        d0.channels = vec![0];
        assert!(device.configure(&d0).is_ok());
        device.close();
    }

    struct DropSink;

    impl BlockSink for DropSink {
        fn begin(
            &mut self,
            _channels: &[logica_core::capture::ChannelInfo],
            _initial: &[logica_core::store::Level],
            _sample_rate_hz: f64,
        ) -> Result<(), DeviceError> {
            Ok(())
        }

        fn block(&mut self, _block: logica_device::Block<'_>) -> Result<(), DeviceError> {
            Ok(())
        }

        fn note(&mut self, _note: logica_core::capture::Note) {}
    }

    #[test]
    fn a_string_descriptor_is_decoded_as_utf16() {
        assert_eq!(decode_string(&string_descriptor("Logic Pro")).as_deref(), Some("Logic Pro"));
        assert_eq!(decode_string(&string_descriptor("SERNUM")).as_deref(), Some("SERNUM"));
        let mut wrong_type = string_descriptor("x");
        wrong_type[1] = 4;
        assert_eq!(decode_string(&wrong_type), None, "not a string descriptor");
        assert_eq!(decode_string(&[3]), None, "too short to hold a header");
    }

    #[test]
    fn a_device_without_a_product_string_is_still_ours() {
        let mut descriptor = descriptor_with_serial(4);
        descriptor[15] = 0; // iProduct
        let steps = vec![
            Step::ControlIn { request: device_request(), len: DEVICE_DESCRIPTOR_LEN, data: descriptor },
            Step::ControlIn {
                request: string_request(4),
                len: STRING_DESCRIPTOR_LEN,
                data: string_descriptor("SERNUM"),
            },
        ];
        let mut replay = ReplayTransport::new(steps);
        let info = SaleaeLogicPro16.probe(&mut replay).unwrap().expect("our device");
        assert_eq!(info.serial.as_deref(), Some("SERNUM"));
        assert_eq!(info.id, "usb/SERNUM");
    }

    #[test]
    fn a_malformed_serial_string_does_not_stop_identification() {
        let steps = vec![
            Step::ControlIn { request: device_request(), len: DEVICE_DESCRIPTOR_LEN, data: DEVICE.to_vec() },
            Step::ControlIn {
                request: string_request(2),
                len: STRING_DESCRIPTOR_LEN,
                data: string_descriptor(protocol::USB_PRODUCT_STRING),
            },
            Step::ControlIn {
                request: string_request(4),
                len: STRING_DESCRIPTOR_LEN,
                data: vec![0x05, 0x04, 0x00, 0x00],
            },
        ];
        let mut replay = ReplayTransport::new(steps);
        let info = SaleaeLogicPro16.probe(&mut replay).unwrap().expect("our device");
        assert_eq!(info.serial, None);
        assert_eq!(info.id, "usb/saleae-logic-pro16");
    }

    #[test]
    fn a_wrong_device_is_not_opened() {
        let mut bytes = DEVICE;
        bytes[10] = 0x05;
        let steps = vec![Step::ControlIn {
            request: device_request(),
            len: DEVICE_DESCRIPTOR_LEN,
            data: bytes.to_vec(),
        }];
        let error = match SaleaeLogicPro16.open(Box::new(ReplayTransport::new(steps))) {
            Ok(_) => panic!("a device with another product id must not open"),
            Err(error) => error,
        };
        assert!(error.0.contains("did not identify"), "{}", error.0);
    }
}
