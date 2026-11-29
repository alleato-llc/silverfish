//! Photoshop's image resource blocks, as a JPEG's APP13 carries them after
//! `Photoshop 3.0\0`: where the IPTC lives (resource 0x0404), with an MD5
//! digest of it (0x0425) that Photoshop checks to see whether another tool
//! changed the IPTC.
//!
//! Each resource is a signature (`8BIM`, or one of a few older ones), an id,
//! a Pascal-string name padded to an even length, a 32-bit size and the
//! data, padded to an even length. Resources silverfish does not edit are
//! kept byte for byte.

use crate::error::{Error, Result};

/// What APP13 starts with when it holds Photoshop resources.
pub const HEADER: &[u8] = b"Photoshop 3.0\0";
/// The IPTC-NAA resource.
pub const IPTC: u16 = 0x0404;
/// The MD5 digest of the IPTC resource.
pub const DIGEST: u16 = 0x0425;

const SIGNATURES: [&[u8; 4]; 5] = [b"8BIM", b"PHUT", b"AgHg", b"DCSR", b"MeSa"];

/// One resource as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    /// Its id.
    pub id: u16,
    /// Its bytes as stored, padding included.
    pub stored: Vec<u8>,
    /// Where its data starts and how long it is, within `stored`.
    pub data: (usize, usize),
}

impl Resource {
    /// Its data.
    pub fn data(&self) -> &[u8] {
        &self.stored[self.data.0..self.data.0 + self.data.1]
    }
}

/// The resources after the header, or a description of where they stop
/// making sense.
pub fn parse(block: &[u8]) -> std::result::Result<Vec<Resource>, String> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at < block.len() {
        // Some writers pad the segment with zeros.
        if block[at..].iter().all(|&b| b == 0) {
            break;
        }
        let head = block
            .get(at..at + 6)
            .ok_or_else(|| format!("Photoshop resource at {at} is cut off"))?;
        if !SIGNATURES.iter().any(|s| head[..4] == s[..]) {
            return Err(format!(
                "byte {at} is not the start of a Photoshop resource"
            ));
        }
        let id = u16::from_be_bytes([head[4], head[5]]);
        let name_len = usize::from(
            *block
                .get(at + 6)
                .ok_or_else(|| format!("Photoshop resource 0x{id:04X} is cut off"))?,
        );
        // The name's length byte and the name, padded to an even length.
        let name = (1 + name_len + 1) & !1;
        let size_at = at + 6 + name;
        let size = block
            .get(size_at..size_at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(|| format!("Photoshop resource 0x{id:04X} is cut off"))?;
        let data_at = size_at + 4;
        let end = data_at
            .checked_add(size)
            .filter(|&e| e <= block.len())
            .ok_or_else(|| {
                format!("Photoshop resource 0x{id:04X}: its {size} bytes run past the segment")
            })?;
        // The padding byte may be missing at the very end.
        let padded = (end + (size & 1)).min(block.len());
        out.push(Resource {
            id,
            stored: block[at..padded].to_vec(),
            data: (data_at - at, size),
        });
        at = padded;
    }
    Ok(out)
}

/// A new `8BIM` resource with an empty name.
pub fn resource(id: u16, data: &[u8]) -> Result<Resource> {
    let size = u32::try_from(data.len())
        .map_err(|_| Error::InvalidEdit("a Photoshop resource over 4 GB".into()))?;
    let mut stored = b"8BIM".to_vec();
    stored.extend(id.to_be_bytes());
    stored.extend([0, 0]);
    stored.extend(size.to_be_bytes());
    stored.extend(data);
    if data.len() % 2 == 1 {
        stored.push(0);
    }
    Ok(Resource {
        id,
        stored,
        data: (12, data.len()),
    })
}

/// The MD5 digest Photoshop keeps of the IPTC data.
pub fn digest(iptc: &[u8]) -> [u8; 16] {
    use md5::{Digest, Md5};
    Md5::digest(iptc).into()
}
