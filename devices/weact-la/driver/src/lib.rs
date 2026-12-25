//! The driver of the WeAct Studio Logic Analyzer V2 (`devices/weact-la/docs/PROTOCOL.md`).
//!
//! **Not registered in the engine**: everything it does comes from the maker's description of the
//! protocol and none of it has been tried on a device (#324).
//!
//! It streams 8 or 16 channels. The device has no trigger, no buffer and no outputs, and no
//! voltage is offered for its threshold because none has been measured.

mod capture;
mod usb;

use logica_device::{
    BlockSink, Capabilities, CaptureConfig, CaptureMode, Device, DeviceError, DeviceInfo, RateLimit,
    RunOutcome, StopSignal, Transport, UsbDriver, UsbFilter,
};
use logica_weact_la_protocol::{Link, MANUFACTURER, PRODUCT, PRODUCT_ID, Setup, VENDOR_ID, Width, rates_hz};

const ID: &str = "weact-la";
const NAME: &str = "WeAct Studio Logic Analyzer V2";
const CHANNELS: u32 = 16;
static FILTERS: [UsbFilter; 1] = [UsbFilter { vendor_id: VENDOR_ID, product_id: Some(PRODUCT_ID) }];

/// Whether a device with the analyser's USB ID and these names is this analyser. The ID is
/// WCH's and other analysers have it, so nothing is sent to a device this says no to. Windows
/// does not know the manufacturer without asking the device; there the product decides.
#[must_use]
pub fn is_this_analyser(manufacturer: Option<&str>, product: Option<&str>) -> bool {
    product == Some(PRODUCT) && manufacturer.is_none_or(|name| name == MANUFACTURER)
}

/// The driver.
pub struct WeactLa;

impl UsbDriver for WeactLa {
    fn id(&self) -> &str {
        ID
    }

    fn name(&self) -> &str {
        NAME
    }

    fn filters(&self) -> &[UsbFilter] {
        &FILTERS
    }

    fn probe(&self, transport: &mut dyn Transport) -> Result<Option<DeviceInfo>, DeviceError> {
        Ok(usb::identify(transport)?.map(|(info, _)| info))
    }

    fn open(&self, mut transport: Box<dyn Transport>) -> Result<Box<dyn Device>, DeviceError> {
        let (info, link) = usb::identify(&mut *transport)?.ok_or_else(|| {
            DeviceError::new("The USB device did not identify as a WeAct Studio Logic Analyzer V2.")
        })?;
        Ok(Box::new(Analyser { transport, info, link, capabilities: capabilities(link), setup: None }))
    }
}

fn capabilities(link: Link) -> Capabilities {
    let limit = |max_channels: u32, width| RateLimit {
        max_channels,
        max_rate_hz: f64::from(rates_hz(link, width)[0]),
        modes: Vec::new(),
        max_samples: None,
    };
    Capabilities {
        channels: (0..CHANNELS).collect(),
        channel_names: (0..CHANNELS).map(|n| format!("D{n}")).collect(),
        // the widest table of the link, slowest first
        rates_hz: rates_hz(link, Width::Eight).iter().rev().map(|&r| f64::from(r)).collect(),
        limits: match link {
            Link::SuperSpeed => vec![limit(CHANNELS, Width::Sixteen)],
            Link::HighSpeed => vec![limit(8, Width::Eight), limit(CHANNELS, Width::Sixteen)],
        },
        max_samples: None,
        modes: vec![CaptureMode::Stream],
        threshold: None,
        outputs: 0,
        trigger_levels: 0,
    }
}

struct Analyser {
    transport: Box<dyn Transport>,
    info: DeviceInfo,
    link: Link,
    capabilities: Capabilities,
    setup: Option<(CaptureConfig, Setup)>,
}

impl Device for Analyser {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn configure(&mut self, config: &CaptureConfig) -> Result<(), DeviceError> {
        self.setup = None;
        self.capabilities.check(config)?;
        if !config.channels.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(DeviceError::new("Give each channel once, lowest first."));
        }
        let width = Width::for_channels(&config.channels)
            .ok_or_else(|| DeviceError::new("Enable at least one channel from D0 to D15."))?;
        // the rate passed `check`; it can still be too fast for the width the channels need
        let setup = rates_hz(self.link, width)
            .iter()
            .find(|&&r| (f64::from(r) - config.sample_rate_hz).abs() <= f64::from(r) * 1e-9)
            .and_then(|&r| Setup::new(self.link, width, r, false))
            .ok_or_else(|| {
                DeviceError::new(format!(
                    "A channel from D8 to D15 needs 16-channel samples, which this USB 2 connection carries at up to {} MS/s. Use D0 to D7 only, lower the rate, or connect with USB 3.",
                    rates_hz(self.link, width)[0] / 1_000_000
                ))
            })?;
        self.setup = Some((config.clone(), setup));
        Ok(())
    }

    fn run(&mut self, sink: &mut dyn BlockSink, stop: &StopSignal) -> Result<RunOutcome, DeviceError> {
        let (config, setup) =
            self.setup.clone().ok_or_else(|| DeviceError::new("Configure the analyser before capturing."))?;
        capture::run(&mut *self.transport, &config, setup, sink, stop)
    }

    fn close(&mut self) {
        // nothing: a stop is sent once, at the end of a capture, and there are no outputs
        self.setup = None;
    }
}
