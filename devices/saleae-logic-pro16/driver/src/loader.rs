//! The images the device needs, read from the installed Logic 2 at runtime (ADR 0014).
//!
//! The bitstream and the FX3 firmware are embedded in the application's library. We locate them by
//! their own text headers and never ship the bytes: a capture reads them from the installation the
//! person already owns.

use std::path::{Path, PathBuf};

use logica_device::DeviceError;

/// The configuration image the frames carry (418,198 bytes, part LFE5U-45F).
pub const IMAGE_LEN: usize = 418_198;
/// The FX3 firmware image (12-byte "CY" header plus code).
pub const FIRMWARE_LEN: usize = 119_824;

const DYLIB: &str =
    "/Applications/Saleae Logic.app/Contents/Resources/macos-arm64/libgraph_server_shared.dylib";
const IMAGE_HEADER: &[u8] = b"Lattice Semiconductor Corporation Bitstream";
const DESIGN: &[u8] = b"Logic_Pro16_Top_ADS528x_lse_impl1.ncd";
const FIRMWARE_MAGIC: &[u8] =
    &[0x43, 0x59, 0x1c, 0xb0, 0xe0, 0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x10, 0x40, 0x2d, 0xe9];

fn library_path() -> PathBuf {
    std::env::var_os("LOGIC_SALEAE_DYLIB").map_or_else(|| PathBuf::from(DYLIB), PathBuf::from)
}

fn find(haystack: &[u8], needle: &[u8]) -> Result<usize, DeviceError> {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
        .ok_or_else(|| DeviceError::new("The installed Logic 2 does not contain the expected saleae image."))
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Result<usize, DeviceError> {
    haystack
        .windows(needle.len())
        .rposition(|w| w == needle)
        .ok_or_else(|| DeviceError::new("The installed Logic 2 does not contain the expected saleae image."))
}

fn read(path: &Path) -> Result<Vec<u8>, DeviceError> {
    std::fs::read(path).map_err(|e| DeviceError::new(format!("Cannot read {}: {e}.", path.display())))
}

/// The configuration image the bitstream frames carry.
pub fn bitstream_image() -> Result<Vec<u8>, DeviceError> {
    bitstream_image_from(&library_path())
}

/// The configuration image found in the library at [`path`].
pub fn bitstream_image_from(path: &Path) -> Result<Vec<u8>, DeviceError> {
    let bytes = read(path)?;
    let design = find(&bytes, DESIGN)?;
    let start = rfind(&bytes[..design], IMAGE_HEADER)?;
    let end = start + IMAGE_LEN;
    if end > bytes.len() {
        return Err(DeviceError::new("The installed Logic 2's bitstream image is truncated."));
    }
    Ok(bytes[start..end].to_vec())
}

/// The FX3 firmware image the bootloader accepts.
pub fn firmware_image() -> Result<Vec<u8>, DeviceError> {
    firmware_image_from(&library_path())
}

/// The firmware image found in the library at [`path`].
pub fn firmware_image_from(path: &Path) -> Result<Vec<u8>, DeviceError> {
    let bytes = read(path)?;
    let start = find(&bytes, FIRMWARE_MAGIC)?;
    let end = start + FIRMWARE_LEN;
    if end > bytes.len() {
        return Err(DeviceError::new("The installed Logic 2's firmware image is truncated."));
    }
    Ok(bytes[start..end].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_images_are_found_by_their_own_headers() {
        let dir = std::env::temp_dir().join(format!("saleae-loader-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lib.dylib");
        let mut data = vec![0u8; 64];
        data.extend_from_slice(IMAGE_HEADER);
        data.extend_from_slice(&[7u8; 16]);
        data.extend_from_slice(DESIGN);
        data.extend_from_slice(&vec![9u8; IMAGE_LEN]);
        data.extend_from_slice(FIRMWARE_MAGIC);
        data.extend_from_slice(&vec![3u8; FIRMWARE_LEN]);
        std::fs::write(&path, &data).unwrap();
        let image = bitstream_image_from(&path).unwrap();
        assert_eq!(image.len(), IMAGE_LEN);
        assert!(image.starts_with(IMAGE_HEADER));
        let firmware = firmware_image_from(&path).unwrap();
        assert_eq!(firmware.len(), FIRMWARE_LEN);
        assert!(firmware.starts_with(FIRMWARE_MAGIC));
        std::fs::remove_dir_all(&dir).ok();
    }
}
