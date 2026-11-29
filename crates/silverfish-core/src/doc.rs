//! The metadata document: what a file holds, as every frontend sees it.

use serde::Serialize;

use crate::container::ContainerItem;
use crate::format::Format;

/// Everything silverfish knows about one file. Frontends show this and
/// nothing else, so what a person sees is what the engine read.
///
/// So far it lists the container. The metadata sections (EXIF, GPS, IPTC,
/// XMP, ICC) are added with the IFD model in step 2 of `PLAN.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MetadataDoc {
    /// The file's format.
    pub format: Format,
    /// The file's size in bytes.
    pub file_bytes: u64,
    /// The segments or chunks the file is made of, in file order.
    pub container: Vec<ContainerItem>,
}
