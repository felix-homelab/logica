//! The engine-facing adapter: the Logic Pro 16 as a `VirtualDriver`, so the existing
//! catalogue lists it. The USB work stays in the driver and the transport; this only enumerates
//! and opens.

use logica_device::usb::NusbTransport;
use logica_device::{Device, DeviceError, DeviceInfo, UsbDriver, VirtualDriver};

use crate::driver::SaleaeLogicPro16;

/// The Saleae Logic Pro 16 as the engine sees it.
pub struct SaleaeLogicPro16EngineDriver;

impl SaleaeLogicPro16EngineDriver {
    fn open_transport() -> Result<Option<NusbTransport>, DeviceError> {
        let filter = SaleaeLogicPro16.filters().first().expect("the Logic Pro 16 has one USB filter");
        NusbTransport::open(filter.vendor_id, filter.product_id.unwrap_or_default())
    }
}

impl VirtualDriver for SaleaeLogicPro16EngineDriver {
    fn id(&self) -> &str {
        "saleae-logic-pro16"
    }

    fn name(&self) -> &str {
        "Saleae Logic Pro 16"
    }

    fn hotplug(&self) -> bool {
        true
    }

    fn enumerate(&self) -> Vec<DeviceInfo> {
        let mut devices = Vec::new();
        if let Ok(Some(mut transport)) = Self::open_transport()
            && let Ok(Some(info)) = SaleaeLogicPro16.probe(&mut transport)
        {
            devices.push(info);
        }
        devices
    }

    fn open(&self, id: &str) -> Result<Box<dyn Device>, DeviceError> {
        let transport = Self::open_transport()?
            .ok_or_else(|| DeviceError::new("No Saleae Logic Pro 16 is connected."))?;
        let device = SaleaeLogicPro16.open(Box::new(transport))?;
        if device.info().id != id {
            return Err(DeviceError::new(
                "The connected Logic Pro 16 has another serial number; reconnect it or refresh the \
                 device list.",
            ));
        }
        Ok(device)
    }
}
