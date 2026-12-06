//! The engine-facing adapter: the DLA as a `VirtualDriver` so the existing catalogue lists
//! it. The USB work stays in the driver and the transport; this only enumerates and opens.

use logica_device::{Device, DeviceError, DeviceInfo, UsbDriver, VirtualDriver};

use super::driver::FnirsiDla;
use logica_device::usb::NusbTransport;

/// The FNIRSI DLA-16/32 Plus as the engine sees it.
pub struct FnirsiDlaEngineDriver;

impl FnirsiDlaEngineDriver {
    fn open_transport() -> Result<Option<NusbTransport>, DeviceError> {
        let filter = FnirsiDla.filters().first().expect("the DLA has one USB filter");
        NusbTransport::open(filter.vendor_id, filter.product_id.unwrap_or_default())
    }
}

impl VirtualDriver for FnirsiDlaEngineDriver {
    fn id(&self) -> &str {
        "fnirsi-dla"
    }

    fn name(&self) -> &str {
        "FNIRSI DLA-16/32 Plus"
    }

    fn hotplug(&self) -> bool {
        true
    }

    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut devices = Vec::new();
        if let Ok(Some(mut transport)) = Self::open_transport()
            && let Ok(Some(info)) = FnirsiDla.probe(&mut transport)
        {
            devices.push(info);
        }
        devices
    }

    fn open(&self, id: &str) -> Result<Box<dyn Device>, DeviceError> {
        let transport =
            Self::open_transport()?.ok_or_else(|| DeviceError::new("No FNIRSI DLA is connected."))?;
        let device = FnirsiDla.open(Box::new(transport))?;
        if device.info().id != id {
            return Err(DeviceError::new(
                "The connected DLA is a different device; reconnect it or refresh the device list.",
            ));
        }
        Ok(device)
    }
}
