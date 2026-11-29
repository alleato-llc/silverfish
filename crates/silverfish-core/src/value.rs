//! Typed values of IFD entries, and how they read to a person.

use serde::Serialize;

/// The value of one IFD entry, by its TIFF type. Decoded from the entry's
/// original bytes, which the entry also keeps.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", content = "values", rename_all = "lowercase")]
pub enum Value {
    /// Type 1.
    Byte(Vec<u8>),
    /// Type 2: the text up to the first NUL, as readers take it. Bytes that
    /// are not UTF-8 are shown replaced; the entry's raw bytes are
    /// untouched.
    Ascii(Vec<String>),
    /// Type 3.
    Short(Vec<u16>),
    /// Type 4, and type 13 (an IFD offset).
    Long(Vec<u32>),
    /// Type 5: numerator, denominator.
    Rational(Vec<(u32, u32)>),
    /// Type 6.
    SByte(Vec<i8>),
    /// Type 7: bytes whose meaning depends on the tag.
    Undefined(Vec<u8>),
    /// Type 8.
    SShort(Vec<i16>),
    /// Type 9.
    SLong(Vec<i32>),
    /// Type 10: numerator, denominator.
    SRational(Vec<(i32, i32)>),
    /// Type 11.
    Float(Vec<f32>),
    /// Type 12.
    Double(Vec<f64>),
    /// A type code TIFF does not define: the four bytes of the entry's
    /// value field, since its size cannot be known.
    Unknown {
        /// The type code as stored.
        code: u16,
        /// The value field.
        field: Vec<u8>,
    },
}

/// Bytes per item of a TIFF type, or `None` for a code TIFF does not define.
pub fn unit_size(type_code: u16) -> Option<u64> {
    match type_code {
        1 | 2 | 6 | 7 => Some(1),
        3 | 8 => Some(2),
        4 | 9 | 11 | 13 => Some(4),
        5 | 10 | 12 => Some(8),
        _ => None,
    }
}

/// The name of a TIFF type, for display and JSON.
pub fn type_name(type_code: u16) -> &'static str {
    match type_code {
        1 => "BYTE",
        2 => "ASCII",
        3 => "SHORT",
        4 => "LONG",
        5 => "RATIONAL",
        6 => "SBYTE",
        7 => "UNDEFINED",
        8 => "SSHORT",
        9 => "SLONG",
        10 => "SRATIONAL",
        11 => "FLOAT",
        12 => "DOUBLE",
        13 => "IFD",
        _ => "unknown",
    }
}

impl Value {
    /// Decode `bytes` (exactly the value's bytes) as `type_code`, in the
    /// block's byte order. Bytes past the last whole item are ignored; the
    /// TIFF layer only ever passes whole items.
    pub fn decode(type_code: u16, bytes: &[u8], little: bool) -> Value {
        let u16_of = |b: &[u8; 2]| {
            if little {
                u16::from_le_bytes(*b)
            } else {
                u16::from_be_bytes(*b)
            }
        };
        let u32_of = |b: &[u8; 4]| {
            if little {
                u32::from_le_bytes(*b)
            } else {
                u32::from_be_bytes(*b)
            }
        };
        let u64_of = |b: &[u8; 8]| {
            if little {
                u64::from_le_bytes(*b)
            } else {
                u64::from_be_bytes(*b)
            }
        };
        // A rational is two 32-bit halves: numerator, then denominator.
        let halves = |b: &[u8; 8]| {
            let (n, d) = b.split_at(4);
            (
                u32_of(n.try_into().expect("four bytes")),
                u32_of(d.try_into().expect("four bytes")),
            )
        };
        let shorts = || bytes.as_chunks::<2>().0.iter().map(u16_of);
        let longs = || bytes.as_chunks::<4>().0.iter().map(u32_of);
        let pairs = || bytes.as_chunks::<8>().0.iter().map(halves);
        match type_code {
            1 => Value::Byte(bytes.to_vec()),
            2 => Value::Ascii(ascii_strings(bytes)),
            3 => Value::Short(shorts().collect()),
            4 | 13 => Value::Long(longs().collect()),
            5 => Value::Rational(pairs().collect()),
            6 => Value::SByte(bytes.iter().map(|&b| b as i8).collect()),
            7 => Value::Undefined(bytes.to_vec()),
            8 => Value::SShort(shorts().map(|x| x as i16).collect()),
            9 => Value::SLong(longs().map(|x| x as i32).collect()),
            10 => Value::SRational(pairs().map(|(n, d)| (n as i32, d as i32)).collect()),
            11 => Value::Float(longs().map(f32::from_bits).collect()),
            12 => Value::Double(
                bytes
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|b| f64::from_bits(u64_of(b)))
                    .collect(),
            ),
            code => Value::Unknown {
                code,
                field: bytes.to_vec(),
            },
        }
    }

    /// The value's TIFF type code, item count and bytes in the block's byte
    /// order: the inverse of [`Value::decode`]. ASCII gets its terminating
    /// NUL here.
    pub fn encode(&self, little: bool) -> (u16, u32, Vec<u8>) {
        let u16b = |v: u16| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let u32b = |v: u32| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let u64b = |v: u64| {
            if little {
                v.to_le_bytes()
            } else {
                v.to_be_bytes()
            }
        };
        let (code, count, bytes): (u16, usize, Vec<u8>) = match self {
            Value::Byte(v) => (1, v.len(), v.clone()),
            Value::Ascii(parts) => {
                let mut b = parts.join("\0").into_bytes();
                b.push(0);
                (2, b.len(), b)
            }
            Value::Short(v) => (3, v.len(), v.iter().flat_map(|&x| u16b(x)).collect()),
            Value::Long(v) => (4, v.len(), v.iter().flat_map(|&x| u32b(x)).collect()),
            Value::Rational(v) => (
                5,
                v.len(),
                v.iter()
                    .flat_map(|&(n, d)| [u32b(n), u32b(d)].concat())
                    .collect(),
            ),
            Value::SByte(v) => (6, v.len(), v.iter().map(|&x| x as u8).collect()),
            Value::Undefined(v) => (7, v.len(), v.clone()),
            Value::SShort(v) => (8, v.len(), v.iter().flat_map(|&x| u16b(x as u16)).collect()),
            Value::SLong(v) => (9, v.len(), v.iter().flat_map(|&x| u32b(x as u32)).collect()),
            Value::SRational(v) => (
                10,
                v.len(),
                v.iter()
                    .flat_map(|&(n, d)| [u32b(n as u32), u32b(d as u32)].concat())
                    .collect(),
            ),
            Value::Float(v) => (
                11,
                v.len(),
                v.iter().flat_map(|&x| u32b(x.to_bits())).collect(),
            ),
            Value::Double(v) => (
                12,
                v.len(),
                v.iter().flat_map(|&x| u64b(x.to_bits())).collect(),
            ),
            Value::Unknown { code, field } => (*code, 1, field.clone()),
        };
        (code, count as u32, bytes)
    }

    /// How many items the value holds: strings count as one each.
    pub fn len(&self) -> usize {
        match self {
            Value::Byte(v) | Value::Undefined(v) => v.len(),
            Value::Ascii(v) => v.len(),
            Value::Short(v) => v.len(),
            Value::Long(v) => v.len(),
            Value::Rational(v) => v.len(),
            Value::SByte(v) => v.len(),
            Value::SShort(v) => v.len(),
            Value::SLong(v) => v.len(),
            Value::SRational(v) => v.len(),
            Value::Float(v) => v.len(),
            Value::Double(v) => v.len(),
            Value::Unknown { .. } => 1,
        }
    }

    /// Whether the value holds no items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first value as an unsigned integer, for tags that hold one
    /// (an IFD pointer, a count).
    pub fn first_u32(&self) -> Option<u32> {
        match self {
            Value::Byte(v) => v.first().map(|&x| u32::from(x)),
            Value::Short(v) => v.first().map(|&x| u32::from(x)),
            Value::Long(v) => v.first().copied(),
            _ => None,
        }
    }

    /// How the value reads to a person, in general terms: strings as they
    /// are, numbers spaced, rationals as `n/d`. Tag-specific readings (a GPS
    /// coordinate) are in [`crate::tags::display`].
    pub fn display(&self) -> String {
        fn list<T: ToString>(v: &[T]) -> String {
            const SHOWN: usize = 16;
            let mut s: Vec<String> = v.iter().take(SHOWN).map(T::to_string).collect();
            if v.len() > SHOWN {
                s.push(format!("... ({} values)", v.len()));
            }
            s.join(" ")
        }
        match self {
            Value::Byte(v) => list(v),
            Value::Ascii(v) => v.join("; "),
            Value::Short(v) => list(v),
            Value::Long(v) => list(v),
            Value::Rational(v) => list(
                &v.iter()
                    .map(|(n, d)| format!("{n}/{d}"))
                    .collect::<Vec<_>>(),
            ),
            Value::SByte(v) => list(v),
            Value::Undefined(v) => undefined(v),
            Value::SShort(v) => list(v),
            Value::SLong(v) => list(v),
            Value::SRational(v) => list(
                &v.iter()
                    .map(|(n, d)| format!("{n}/{d}"))
                    .collect::<Vec<_>>(),
            ),
            Value::Float(v) => list(v),
            Value::Double(v) => list(v),
            Value::Unknown { code, field } => {
                format!("type {code}, field {}", hex(field))
            }
        }
    }
}

/// ASCII bytes read as text: up to the first NUL. That is where readers,
/// ExifTool among them, end a string, and it matters in practice: makers
/// write text into fixed-size fields and leave whatever follows the NUL
/// (Canon's `LensModel` is 70 bytes, often with leftovers past the name).
/// TIFF allows several NUL-separated strings in one value, which nothing in
/// the corpus uses; the raw bytes keep everything either way.
fn ascii_strings(bytes: &[u8]) -> Vec<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    vec![String::from_utf8_lossy(&bytes[..end]).into_owned()]
}

/// UNDEFINED bytes: short printable ones (a version like `0232`) as text,
/// anything else by size.
fn undefined(bytes: &[u8]) -> String {
    let printable = bytes.iter().all(|&b| b.is_ascii_graphic() || b == b' ');
    if !bytes.is_empty() && bytes.len() <= 32 && printable {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        format!("({} bytes)", bytes.len())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
