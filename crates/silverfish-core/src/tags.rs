//! Tag names and tag-specific readings, by IFD.
//!
//! Names follow the EXIF 2.32 and TIFF 6.0 specifications (with the GPS
//! tags prefixed `GPS`, as the specification writes them). A tag that is not
//! in these tables is still read and kept; it is shown by number.

use crate::tiff::IfdKind;
use crate::value::Value;

/// The name of `tag` in an IFD of `kind`, if it is a known tag.
pub fn name(kind: IfdKind, tag: u16) -> Option<&'static str> {
    let table: &[(u16, &str)] = match kind {
        IfdKind::Ifd0 | IfdKind::Ifd1 => TIFF,
        IfdKind::Exif => EXIF,
        IfdKind::Gps => GPS,
        IfdKind::Interop => INTEROP,
        // A maker's tags are named by its MakerNote reader.
        IfdKind::MakerNote | IfdKind::Xmp => return None,
        IfdKind::Iptc => return crate::iptc::name(tag),
    };
    table.iter().find(|(t, _)| *t == tag).map(|(_, n)| *n)
}

/// The name to show for `tag`: its name, or its number when unknown.
pub fn label(kind: IfdKind, tag: u16) -> String {
    if kind == IfdKind::Iptc {
        return crate::iptc::label(tag);
    }
    name(kind, tag)
        .map(str::to_string)
        .unwrap_or_else(|| format!("Tag 0x{tag:04X}"))
}

/// Every IFD and tag a name refers to, for finding a tag by name. Names are
/// matched without regard to case.
pub fn find(name: &str) -> Vec<(IfdKind, u16)> {
    let mut found = Vec::new();
    for (kind, table) in [
        (IfdKind::Ifd0, TIFF),
        (IfdKind::Exif, EXIF),
        (IfdKind::Gps, GPS),
        (IfdKind::Interop, INTEROP),
    ] {
        for (tag, n) in table {
            if n.eq_ignore_ascii_case(name) {
                found.push((kind, *tag));
            }
        }
    }
    found.extend(crate::iptc::find(name).map(|tag| (IfdKind::Iptc, tag)));
    found
}

/// The TIFF type a tag is written as when the file does not have it yet,
/// for the tags silverfish can add. A tag the file already has keeps its
/// stored type.
pub fn default_type(kind: IfdKind, tag: u16) -> Option<u16> {
    const ASCII: u16 = 2;
    const SHORT: u16 = 3;
    const RATIONAL: u16 = 5;
    match (kind, tag) {
        (
            IfdKind::Ifd0 | IfdKind::Ifd1,
            0x010D | 0x010E | 0x010F | 0x0110 | 0x0131 | 0x0132 | 0x013B | 0x013C | 0x8298,
        ) => Some(ASCII),
        (IfdKind::Ifd0 | IfdKind::Ifd1, 0x0112 | 0x0128) => Some(SHORT),
        (IfdKind::Ifd0 | IfdKind::Ifd1, 0x011A | 0x011B) => Some(RATIONAL),
        (
            IfdKind::Exif,
            0x9003 | 0x9004 | 0x9010 | 0x9011 | 0x9012 | 0x9290 | 0x9291 | 0x9292 | 0xA420 | 0xA430
            | 0xA431 | 0xA433 | 0xA434 | 0xA435,
        ) => Some(ASCII),
        (IfdKind::Exif, 0x8827 | 0x8822 | 0x9207 | 0x9208 | 0x9209 | 0xA405) => Some(SHORT),
        (IfdKind::Exif, 0x829A | 0x829D | 0x920A | 0x9202 | 0x9205) => Some(RATIONAL),
        (IfdKind::Gps, 0x01 | 0x03 | 0x12 | 0x1D) => Some(ASCII),
        (IfdKind::Gps, 0x02 | 0x04 | 0x06 | 0x07) => Some(RATIONAL),
        (IfdKind::Gps, 0x05) => Some(1),
        _ => None,
    }
}

/// Whether a tag holds an EXIF date and time (`YYYY:MM:DD HH:MM:SS`).
pub fn is_date_time(kind: IfdKind, tag: u16) -> bool {
    matches!(
        (kind, tag),
        (IfdKind::Ifd0 | IfdKind::Ifd1, 0x0132) | (IfdKind::Exif, 0x9003 | 0x9004)
    )
}

/// How the value of `tag` reads to a person. Most tags read as their value
/// does; a few have a reading of their own.
pub fn display(kind: IfdKind, tag: u16, value: &Value) -> String {
    match (kind, tag, value) {
        // Latitude, longitude and their destination forms: degrees,
        // minutes, seconds.
        (IfdKind::Gps, 0x02 | 0x04 | 0x14 | 0x16, Value::Rational(v)) if v.len() == 3 => {
            let [d, m, s] = [v[0], v[1], v[2]].map(ratio);
            format!("{}\u{b0} {}' {}\"", d, m, s)
        }
        // GPSTimeStamp: hours, minutes, seconds (UTC).
        (IfdKind::Gps, 0x07, Value::Rational(v)) if v.len() == 3 => {
            let [h, m, s] = [v[0], v[1], v[2]].map(ratio);
            format!("{h}:{m:0>2}:{s:0>2} UTC")
        }
        (IfdKind::Exif, 0x927C, Value::Undefined(bytes)) => {
            format!("({} bytes, kept as stored)", bytes.len())
        }
        _ => value.display(),
    }
}

/// A rational as a short decimal: `40`, `54.82`, `?` for a zero
/// denominator.
fn ratio((n, d): (u32, u32)) -> String {
    if d == 0 {
        return "?".into();
    }
    if n % d == 0 {
        return (n / d).to_string();
    }
    let v = f64::from(n) / f64::from(d);
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

const TIFF: &[(u16, &str)] = &[
    (0x00FE, "NewSubfileType"),
    (0x00FF, "SubfileType"),
    (0x0100, "ImageWidth"),
    (0x0101, "ImageLength"),
    (0x0102, "BitsPerSample"),
    (0x0103, "Compression"),
    (0x0106, "PhotometricInterpretation"),
    (0x010A, "FillOrder"),
    (0x010D, "DocumentName"),
    (0x010E, "ImageDescription"),
    (0x010F, "Make"),
    (0x0110, "Model"),
    (0x0111, "StripOffsets"),
    (0x0112, "Orientation"),
    (0x0115, "SamplesPerPixel"),
    (0x0116, "RowsPerStrip"),
    (0x0117, "StripByteCounts"),
    (0x011A, "XResolution"),
    (0x011B, "YResolution"),
    (0x011C, "PlanarConfiguration"),
    (0x0128, "ResolutionUnit"),
    (0x012D, "TransferFunction"),
    (0x0131, "Software"),
    (0x0132, "DateTime"),
    (0x013B, "Artist"),
    (0x013C, "HostComputer"),
    (0x013E, "WhitePoint"),
    (0x013F, "PrimaryChromaticities"),
    (0x0142, "TileWidth"),
    (0x0143, "TileLength"),
    (0x0144, "TileOffsets"),
    (0x0145, "TileByteCounts"),
    (0x014A, "SubIFDs"),
    (0x0152, "ExtraSamples"),
    (0x0153, "SampleFormat"),
    (0x0201, "JPEGInterchangeFormat"),
    (0x0202, "JPEGInterchangeFormatLength"),
    (0x0211, "YCbCrCoefficients"),
    (0x0212, "YCbCrSubSampling"),
    (0x0213, "YCbCrPositioning"),
    (0x0214, "ReferenceBlackWhite"),
    (0x02BC, "XMLPacket"),
    (0x4746, "Rating"),
    (0x4749, "RatingPercent"),
    (0x8298, "Copyright"),
    (0x83BB, "IPTC-NAA"),
    (0x8649, "ImageResources"),
    (0x8769, "ExifIFDPointer"),
    (0x8773, "InterColorProfile"),
    (0x8825, "GPSInfoIFDPointer"),
    (0x9C9B, "XPTitle"),
    (0x9C9C, "XPComment"),
    (0x9C9D, "XPAuthor"),
    (0x9C9E, "XPKeywords"),
    (0x9C9F, "XPSubject"),
    (0xC4A5, "PrintImageMatching"),
];

const EXIF: &[(u16, &str)] = &[
    (0x829A, "ExposureTime"),
    (0x829D, "FNumber"),
    (0x8822, "ExposureProgram"),
    (0x8824, "SpectralSensitivity"),
    (0x8827, "PhotographicSensitivity"),
    (0x8828, "OECF"),
    (0x8830, "SensitivityType"),
    (0x8831, "StandardOutputSensitivity"),
    (0x8832, "RecommendedExposureIndex"),
    (0x8833, "ISOSpeed"),
    (0x8834, "ISOSpeedLatitudeyyy"),
    (0x8835, "ISOSpeedLatitudezzz"),
    (0x9000, "ExifVersion"),
    (0x9003, "DateTimeOriginal"),
    (0x9004, "DateTimeDigitized"),
    (0x9010, "OffsetTime"),
    (0x9011, "OffsetTimeOriginal"),
    (0x9012, "OffsetTimeDigitized"),
    (0x9101, "ComponentsConfiguration"),
    (0x9102, "CompressedBitsPerPixel"),
    (0x9201, "ShutterSpeedValue"),
    (0x9202, "ApertureValue"),
    (0x9203, "BrightnessValue"),
    (0x9204, "ExposureBiasValue"),
    (0x9205, "MaxApertureValue"),
    (0x9206, "SubjectDistance"),
    (0x9207, "MeteringMode"),
    (0x9208, "LightSource"),
    (0x9209, "Flash"),
    (0x920A, "FocalLength"),
    (0x9214, "SubjectArea"),
    (0x927C, "MakerNote"),
    (0x9286, "UserComment"),
    (0x9290, "SubSecTime"),
    (0x9291, "SubSecTimeOriginal"),
    (0x9292, "SubSecTimeDigitized"),
    (0x9400, "Temperature"),
    (0x9401, "Humidity"),
    (0x9402, "Pressure"),
    (0x9403, "WaterDepth"),
    (0x9404, "Acceleration"),
    (0x9405, "CameraElevationAngle"),
    (0xA000, "FlashpixVersion"),
    (0xA001, "ColorSpace"),
    (0xA002, "PixelXDimension"),
    (0xA003, "PixelYDimension"),
    (0xA004, "RelatedSoundFile"),
    (0xA005, "InteroperabilityIFDPointer"),
    (0xA20B, "FlashEnergy"),
    (0xA20C, "SpatialFrequencyResponse"),
    (0xA20E, "FocalPlaneXResolution"),
    (0xA20F, "FocalPlaneYResolution"),
    (0xA210, "FocalPlaneResolutionUnit"),
    (0xA214, "SubjectLocation"),
    (0xA215, "ExposureIndex"),
    (0xA217, "SensingMethod"),
    (0xA300, "FileSource"),
    (0xA301, "SceneType"),
    (0xA302, "CFAPattern"),
    (0xA401, "CustomRendered"),
    (0xA402, "ExposureMode"),
    (0xA403, "WhiteBalance"),
    (0xA404, "DigitalZoomRatio"),
    (0xA405, "FocalLengthIn35mmFilm"),
    (0xA406, "SceneCaptureType"),
    (0xA407, "GainControl"),
    (0xA408, "Contrast"),
    (0xA409, "Saturation"),
    (0xA40A, "Sharpness"),
    (0xA40B, "DeviceSettingDescription"),
    (0xA40C, "SubjectDistanceRange"),
    (0xA420, "ImageUniqueID"),
    (0xA430, "CameraOwnerName"),
    (0xA431, "BodySerialNumber"),
    (0xA432, "LensSpecification"),
    (0xA433, "LensMake"),
    (0xA434, "LensModel"),
    (0xA435, "LensSerialNumber"),
    (0xA460, "CompositeImage"),
    (0xA500, "Gamma"),
];

const GPS: &[(u16, &str)] = &[
    (0x00, "GPSVersionID"),
    (0x01, "GPSLatitudeRef"),
    (0x02, "GPSLatitude"),
    (0x03, "GPSLongitudeRef"),
    (0x04, "GPSLongitude"),
    (0x05, "GPSAltitudeRef"),
    (0x06, "GPSAltitude"),
    (0x07, "GPSTimeStamp"),
    (0x08, "GPSSatellites"),
    (0x09, "GPSStatus"),
    (0x0A, "GPSMeasureMode"),
    (0x0B, "GPSDOP"),
    (0x0C, "GPSSpeedRef"),
    (0x0D, "GPSSpeed"),
    (0x0E, "GPSTrackRef"),
    (0x0F, "GPSTrack"),
    (0x10, "GPSImgDirectionRef"),
    (0x11, "GPSImgDirection"),
    (0x12, "GPSMapDatum"),
    (0x13, "GPSDestLatitudeRef"),
    (0x14, "GPSDestLatitude"),
    (0x15, "GPSDestLongitudeRef"),
    (0x16, "GPSDestLongitude"),
    (0x17, "GPSDestBearingRef"),
    (0x18, "GPSDestBearing"),
    (0x19, "GPSDestDistanceRef"),
    (0x1A, "GPSDestDistance"),
    (0x1B, "GPSProcessingMethod"),
    (0x1C, "GPSAreaInformation"),
    (0x1D, "GPSDateStamp"),
    (0x1E, "GPSDifferential"),
    (0x1F, "GPSHPositioningError"),
];

const INTEROP: &[(u16, &str)] = &[
    (0x0001, "InteroperabilityIndex"),
    (0x0002, "InteroperabilityVersion"),
    (0x1000, "RelatedImageFileFormat"),
    (0x1001, "RelatedImageWidth"),
    (0x1002, "RelatedImageLength"),
];
