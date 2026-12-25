//! What a file is, told from its first bytes, never from its name.
//!
//! Only the head of a file is looked at, at most [`HEAD_BYTES`]; nothing is decoded, no
//! picture, sound or video is unpacked, and no length a file states is used to allocate or
//! to read further. Every format is recognised by a signature and, where the head is fixed,
//! by the values a valid file must have there; a head that starts like a format and breaks
//! its rules is [`Sniffed::Damaged`], not taken for something else. Width and height are
//! stated only for PNG, whose fixed head holds them and is protected by a checksum; for every
//! other format they stay unknown rather than guessed.

use serde::{Deserialize, Serialize};

/// The most bytes of a file that are looked at to tell what it is.
pub const HEAD_BYTES: usize = 64 * 1024;

/// The largest width or height PNG allows: 2³¹ − 1.
const PNG_MAX_SIDE: u32 = 0x7FFF_FFFF;

/// What a media file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    /// A picture.
    Image,
    /// A sound.
    Audio,
    /// A video. For MPEG-4 and QuickTime this is what the container declares; whether it
    /// really holds a video track is not checked.
    Video,
}

impl MediaKind {
    /// Every kind, in a fixed order.
    pub const ALL: [Self; 3] = [Self::Image, Self::Audio, Self::Video];
}

/// The format of a media file, as its first bytes show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaFormat {
    /// PNG picture.
    Png,
    /// JPEG picture.
    Jpeg,
    /// GIF picture.
    Gif,
    /// WebP picture.
    Webp,
    /// HEIF picture, as phones save photos (`.heic`).
    Heif,
    /// AVIF picture.
    Avif,
    /// WAV sound (RIFF/WAVE).
    Wav,
    /// FLAC sound.
    Flac,
    /// MP3 sound that starts with an ID3 tag.
    Mp3,
    /// Ogg sound: Vorbis, Opus, FLAC or Speex.
    Ogg,
    /// MPEG-4 sound (`.m4a`).
    M4a,
    /// MPEG-4 or QuickTime video.
    Mp4,
}

impl MediaFormat {
    /// Every format, in a fixed order.
    pub const ALL: [Self; 12] = [
        Self::Png,
        Self::Jpeg,
        Self::Gif,
        Self::Webp,
        Self::Heif,
        Self::Avif,
        Self::Wav,
        Self::Flac,
        Self::Mp3,
        Self::Ogg,
        Self::M4a,
        Self::Mp4,
    ];

    /// What the format holds.
    pub fn kind(self) -> MediaKind {
        match self {
            Self::Png | Self::Jpeg | Self::Gif | Self::Webp | Self::Heif | Self::Avif => {
                MediaKind::Image
            }
            Self::Wav | Self::Flac | Self::Mp3 | Self::Ogg | Self::M4a => MediaKind::Audio,
            Self::Mp4 => MediaKind::Video,
        }
    }

    /// The extension of the copy EasyLabs keeps of a file of this format.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Heif => "heic",
            Self::Avif => "avif",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
            Self::M4a => "m4a",
            Self::Mp4 => "mp4",
        }
    }

    /// Whether `extension`, in any case, is one a file of this format usually has.
    pub fn fits_extension(self, extension: &str) -> bool {
        let usual: &[&str] = match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
            Self::Gif => &["gif"],
            Self::Webp => &["webp"],
            Self::Heif => &["heic", "heif", "hif"],
            Self::Avif => &["avif"],
            Self::Wav => &["wav", "wave"],
            Self::Flac => &["flac"],
            Self::Mp3 => &["mp3"],
            Self::Ogg => &["ogg", "oga", "opus", "spx"],
            Self::M4a => &["m4a", "m4b", "mp4"],
            Self::Mp4 => &["mp4", "m4v", "mov", "qt", "3gp", "3g2"],
        };
        usual
            .iter()
            .any(|usual| usual.eq_ignore_ascii_case(extension))
    }

    /// The format whose copies have the extension `extension`, exactly as EasyLabs writes it.
    pub(crate) fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|format| format.extension() == extension)
    }
}

/// Whether a picture carries details about where, when, by whom and with which device it was
/// made, as a camera, a phone or an editing program writes them.
///
/// Known are: in a JPEG an EXIF or XMP segment and a Photoshop segment with a caption block
/// (IPTC), EXIF or XMP; in a PNG an `eXIf` chunk, XMP, and the text chunks in which
/// ImageMagick and ExifTool keep such blocks; in a WebP an EXIF or XMP chunk or a flag that
/// announces one. Details in another place, such as a free text or the picture itself, are
/// not looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotoDetails {
    /// Such a block was found in the head of the file, or the head announces one.
    Found,
    /// The head was read up to the end of the places such a block is known to stand in, and
    /// there is none. This does not say that the picture gives nothing away.
    NoneFound,
    /// The format or the length of the head does not let this be told without decoding.
    NotChecked,
}

/// What the head of a file shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sniffed {
    /// A media file of a format EasyLabs knows.
    Media(Head),
    /// The file starts like `format` but breaks its rules: cut short or damaged.
    Damaged(MediaFormat),
    /// A program or script: never taken as media.
    Executable,
    /// Nothing EasyLabs knows as media.
    Unknown,
}

/// What the head of a media file states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Head {
    /// The format.
    pub format: MediaFormat,
    /// Width and height in pixels, where the head states them (PNG).
    pub size: Option<(u32, u32)>,
    /// Whether a picture carries details about how it was made; `None` for sound and video.
    pub details: Option<PhotoDetails>,
}

impl Head {
    fn plain(format: MediaFormat) -> Sniffed {
        let details = (format.kind() == MediaKind::Image).then_some(PhotoDetails::NotChecked);
        Sniffed::Media(Self {
            format,
            size: None,
            details,
        })
    }

    fn picture(format: MediaFormat, details: PhotoDetails) -> Sniffed {
        Sniffed::Media(Self {
            format,
            size: None,
            details: Some(details),
        })
    }
}

/// Tells what a file of `size` bytes is from `head`, its first bytes (at most
/// [`HEAD_BYTES`] are looked at). Never panics, allocates nothing and runs in time linear in
/// the head, whatever the bytes.
pub fn sniff(head: &[u8], size: u64) -> Sniffed {
    let head = head.get(..HEAD_BYTES).unwrap_or(head);
    if head.is_empty() {
        return Sniffed::Unknown;
    }
    if is_executable(head) {
        return Sniffed::Executable;
    }
    if let Some(found) = png(head) {
        return found;
    }
    if head.starts_with(b"\xFF\xD8\xFF") {
        return jpeg(head);
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return if head.len() >= 13 {
            Head::plain(MediaFormat::Gif)
        } else {
            Sniffed::Damaged(MediaFormat::Gif)
        };
    }
    if head.starts_with(b"RIFF") && head.len() >= 12 {
        match head.get(8..12) {
            Some(b"WEBP") => return webp(head, size),
            Some(b"WAVE") => return wave(head, size),
            _ => {}
        }
    }
    if head.starts_with(b"fLaC") {
        // The first block is STREAMINFO (type 0) of 34 bytes.
        let valid = head.len() >= 8 && head[4] & 0x7F == 0 && head[5..8] == [0, 0, 34];
        return if valid {
            Head::plain(MediaFormat::Flac)
        } else {
            Sniffed::Damaged(MediaFormat::Flac)
        };
    }
    if head.starts_with(b"ID3") {
        return id3(head);
    }
    if head.starts_with(b"OggS") {
        return ogg(head);
    }
    if head.get(4..8) == Some(b"ftyp") {
        return iso_media(head, size);
    }
    Sniffed::Unknown
}

/// Whether `head` starts a program or a script: Windows and DOS programs (`MZ`), ELF,
/// Mach-O and Java classes, and scripts with `#!`.
fn is_executable(head: &[u8]) -> bool {
    const SIGNATURES: [&[u8]; 8] = [
        b"MZ",
        b"\x7FELF",
        b"\xFE\xED\xFA\xCE",
        b"\xFE\xED\xFA\xCF",
        b"\xCE\xFA\xED\xFE",
        b"\xCF\xFA\xED\xFE",
        b"\xCA\xFE\xBA\xBE",
        b"#!",
    ];
    SIGNATURES
        .iter()
        .any(|signature| head.starts_with(signature))
}

/// The CRC-32 of PNG chunks (ISO 3309, reflected, polynomial 0xEDB88320) over `bytes`.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// A PNG: its signature, and the IHDR chunk right after it with its length, its values and
/// its checksum. `None` if `head` does not start like a PNG.
fn png(head: &[u8]) -> Option<Sniffed> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1A\n";
    let signature_part = &head[..head.len().min(SIGNATURE.len())];
    if !SIGNATURE.starts_with(signature_part) || signature_part.len() < 4 {
        return None;
    }
    let damaged = Some(Sniffed::Damaged(MediaFormat::Png));
    // Signature, IHDR length and type, 13 bytes of data, checksum.
    if head.len() < 33 || !head.starts_with(SIGNATURE) || head[8..16] != *b"\0\0\0\x0DIHDR" {
        return damaged;
    }
    let (Some(width), Some(height), Some(stated)) =
        (be32(head, 16), be32(head, 20), be32(head, 29))
    else {
        return damaged;
    };
    let (depth, colour, compression, filter, interlace) =
        (head[24], head[25], head[26], head[27], head[28]);
    let depths: &[u8] = match colour {
        0 => &[1, 2, 4, 8, 16],
        3 => &[1, 2, 4, 8],
        2 | 4 | 6 => &[8, 16],
        _ => &[],
    };
    let valid = (1..=PNG_MAX_SIDE).contains(&width)
        && (1..=PNG_MAX_SIDE).contains(&height)
        && depths.contains(&depth)
        && compression == 0
        && filter == 0
        && interlace <= 1
        && crc32(&head[12..29]) == stated;
    if !valid {
        return damaged;
    }
    Some(Sniffed::Media(Head {
        format: MediaFormat::Png,
        size: Some((width, height)),
        details: Some(png_details(head)),
    }))
}

/// Whether the chunks of a PNG in `head` hold an `eXIf` chunk or a text chunk with details
/// (see [`is_details_keyword`]).
/// The chunks are walked by their stated lengths, which are only added to a position and
/// never used to read or allocate; the walk ends at `IEND`, at a broken chunk or at the end
/// of the head.
fn png_details(head: &[u8]) -> PhotoDetails {
    let mut at = 8_usize;
    loop {
        let (Some(length), Some(kind)) = (be32(head, at), head.get(at + 4..at + 8)) else {
            return PhotoDetails::NotChecked;
        };
        match kind {
            b"eXIf" => return PhotoDetails::Found,
            b"tEXt" | b"zTXt" | b"iTXt"
                if is_details_keyword(head.get(at + 8..).unwrap_or_default()) =>
            {
                return PhotoDetails::Found;
            }
            b"IEND" => return PhotoDetails::NoneFound,
            _ => {}
        }
        if length > PNG_MAX_SIDE {
            return PhotoDetails::NotChecked;
        }
        let Some(next) = (length as usize)
            .checked_add(12)
            .and_then(|step| at.checked_add(step))
        else {
            return PhotoDetails::NotChecked;
        };
        at = next;
    }
}

/// Whether a PNG text chunk whose data starts with `data` holds XMP, or an EXIF, XMP, IPTC or
/// Photoshop block written as text: ImageMagick and older versions of ExifTool call such a
/// chunk `Raw profile type` and the name of the block. A colour profile kept that way says
/// nothing about how the picture was made.
fn is_details_keyword(data: &[u8]) -> bool {
    const RAW_PROFILE: &[u8] = b"Raw profile type ";
    // A keyword has at most 79 bytes and ends with a zero byte.
    let Some(length) = data.iter().take(80).position(|byte| *byte == 0) else {
        return false;
    };
    let keyword = &data[..length];
    let is_profile = keyword
        .get(..RAW_PROFILE.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(RAW_PROFILE));
    if is_profile {
        let name = &keyword[RAW_PROFILE.len()..];
        !name.eq_ignore_ascii_case(b"icc") && !name.eq_ignore_ascii_case(b"icm")
    } else {
        keyword.eq_ignore_ascii_case(b"XML:com.adobe.xmp")
    }
}

/// A JPEG: `FF D8 FF` and a marker that may follow the start of an image. Its segments are
/// walked up to the start of the picture data to find a segment with details: APP1 with EXIF
/// or XMP, APP13 with the blocks of Photoshop.
fn jpeg(head: &[u8]) -> Sniffed {
    let Some(&marker) = head.get(3) else {
        return Sniffed::Damaged(MediaFormat::Jpeg);
    };
    // The markers of segments, not the start or end of an image or the restart markers.
    if !(0xC0..=0xFE).contains(&marker) || matches!(marker, 0xD0..=0xD9) {
        return Sniffed::Damaged(MediaFormat::Jpeg);
    }
    Head::picture(MediaFormat::Jpeg, jpeg_details(head))
}

fn jpeg_details(head: &[u8]) -> PhotoDetails {
    let mut at = 2_usize;
    loop {
        if head.get(at) != Some(&0xFF) {
            return PhotoDetails::NotChecked;
        }
        // Fill bytes: any number of FF before the marker.
        while head.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        let Some(&marker) = head.get(at + 1) else {
            return PhotoDetails::NotChecked;
        };
        match marker {
            // Start of the picture data or end of the image: every APPn is behind.
            0xDA | 0xD9 => return PhotoDetails::NoneFound,
            // Markers without a length.
            0x01 | 0xD0..=0xD7 => {
                at += 2;
                continue;
            }
            _ => {}
        }
        let Some(length) = head
            .get(at + 2..at + 4)
            .map(|bytes| usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
        else {
            return PhotoDetails::NotChecked;
        };
        if length < 2 {
            return PhotoDetails::NotChecked;
        }
        let next = at + 2 + length;
        let payload = head.get(at + 4..next.min(head.len())).unwrap_or_default();
        let found = match marker {
            0xE1 => {
                payload.starts_with(b"Exif\0\0")
                    || payload.starts_with(b"http://ns.adobe.com/xap/1.0/\0")
            }
            0xED => payload.starts_with(b"Photoshop 3.0\0") && holds_photoshop_details(payload),
            _ => false,
        };
        if found {
            return PhotoDetails::Found;
        }
        at = next;
    }
}

/// Whether a Photoshop segment holds a caption block (IPTC, resource 0x0404), EXIF (0x0422,
/// 0x0423) or XMP (0x0424). Each resource starts with `8BIM` and its number.
fn holds_photoshop_details(payload: &[u8]) -> bool {
    payload.windows(6).any(|bytes| {
        bytes.starts_with(b"8BIM\x04") && matches!(bytes[5], 0x04 | 0x22 | 0x23 | 0x24)
    })
}

/// A WebP: a RIFF container of the stated size with a `VP8 `, `VP8L` or `VP8X` chunk first.
fn webp(head: &[u8], size: u64) -> Sniffed {
    let damaged = Sniffed::Damaged(MediaFormat::Webp);
    let Some(stated) = le32(head, 4) else {
        return damaged;
    };
    if u64::from(stated) + 8 > size || stated < 4 {
        return damaged;
    }
    match head.get(12..16) {
        Some(b"VP8 " | b"VP8L") => {}
        Some(b"VP8X") => match head.get(20) {
            Some(flags) if flags & 0x0C != 0 => {
                return Head::picture(MediaFormat::Webp, PhotoDetails::Found);
            }
            Some(_) => {}
            None => return damaged,
        },
        _ => return damaged,
    }
    Head::picture(MediaFormat::Webp, webp_details(head, u64::from(stated) + 8))
}

/// Whether the container of a WebP, which ends at `end`, holds an EXIF or XMP chunk. The
/// flags in the head only announce such chunks, and programs that add one may leave the
/// flags as they were. The chunks are walked by their stated lengths, as in a PNG; a picture
/// chunk that fills the rest of the container leaves no room for another.
fn webp_details(head: &[u8], end: u64) -> PhotoDetails {
    let mut at = 12_u64;
    while at + 8 <= end {
        let start = usize::try_from(at).unwrap_or(usize::MAX);
        let kind = start.checked_add(4).and_then(|to| head.get(start..to));
        let length = start.checked_add(4).and_then(|from| le32(head, from));
        let (Some(kind), Some(length)) = (kind, length) else {
            return PhotoDetails::NotChecked;
        };
        if matches!(kind, b"EXIF" | b"XMP ") {
            return PhotoDetails::Found;
        }
        // A chunk of an odd length is followed by one byte of padding.
        at += 8 + u64::from(length) + u64::from(length % 2);
    }
    PhotoDetails::NoneFound
}

/// A WAV: a RIFF container of the stated size, at most the file.
fn wave(head: &[u8], size: u64) -> Sniffed {
    match le32(head, 4) {
        Some(stated) if stated >= 4 && u64::from(stated) + 8 <= size => {
            Head::plain(MediaFormat::Wav)
        }
        _ => Sniffed::Damaged(MediaFormat::Wav),
    }
}

/// An MP3 that starts with an ID3v2 tag: version 2 to 4 and a size in four bytes of seven
/// bits each. MPEG audio without such a tag is not told apart from other bytes and stays
/// unknown.
fn id3(head: &[u8]) -> Sniffed {
    let valid = head.len() >= 10
        && (2..=4).contains(&head[3])
        && head[4] != 0xFF
        && head[6..10].iter().all(|byte| *byte < 0x80);
    if valid {
        Head::plain(MediaFormat::Mp3)
    } else {
        Sniffed::Damaged(MediaFormat::Mp3)
    }
}

/// An Ogg file whose first page is valid and whose first packet starts a sound stream:
/// Vorbis, Opus, FLAC or Speex. Ogg with video or anything else stays unknown.
fn ogg(head: &[u8]) -> Sniffed {
    let damaged = Sniffed::Damaged(MediaFormat::Ogg);
    // Version 0, a header type of the three known flags, and the count of segments.
    if head.len() < 27 || head[4] != 0 || head[5] > 7 {
        return damaged;
    }
    let packet_at = 27 + usize::from(head[26]);
    let Some(packet) = head.get(packet_at..) else {
        return damaged;
    };
    const SOUND: [&[u8]; 4] = [b"\x01vorbis", b"OpusHead", b"\x7FFLAC", b"Speex   "];
    if SOUND.iter().any(|start| packet.starts_with(start)) {
        Head::plain(MediaFormat::Ogg)
    } else {
        Sniffed::Unknown
    }
}

/// An ISO media file (MPEG-4, QuickTime, HEIF, AVIF): an `ftyp` box of a valid size whose
/// major brand says what the container holds. An unknown brand stays unknown.
fn iso_media(head: &[u8], size: u64) -> Sniffed {
    let Some(stated) = be32(head, 0) else {
        return Sniffed::Unknown;
    };
    let Some(brand) = head.get(8..12) else {
        return Sniffed::Unknown;
    };
    let printable = brand
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b' ');
    if stated < 16 || u64::from(stated) > size || stated % 4 != 0 || !printable {
        return Sniffed::Unknown;
    }
    const IMAGES: [(&[u8], MediaFormat); 8] = [
        (b"heic", MediaFormat::Heif),
        (b"heix", MediaFormat::Heif),
        (b"heim", MediaFormat::Heif),
        (b"heis", MediaFormat::Heif),
        (b"mif1", MediaFormat::Heif),
        (b"msf1", MediaFormat::Heif),
        (b"avif", MediaFormat::Avif),
        (b"avis", MediaFormat::Avif),
    ];
    const SOUND: [&[u8]; 4] = [b"M4A ", b"M4B ", b"M4P ", b"F4A "];
    const VIDEO: [&[u8]; 21] = [
        b"isom", b"iso2", b"iso3", b"iso4", b"iso5", b"iso6", b"mp41", b"mp42", b"avc1", b"M4V ",
        b"M4VH", b"M4VP", b"qt  ", b"3gp4", b"3gp5", b"3gp6", b"3g2a", b"dash", b"MSNV", b"f4v ",
        b"mmp4",
    ];
    if let Some((_, format)) = IMAGES.iter().find(|(name, _)| *name == brand) {
        return Head::plain(*format);
    }
    if SOUND.contains(&brand) {
        return Head::plain(MediaFormat::M4a);
    }
    if VIDEO.contains(&brand) {
        return Head::plain(MediaFormat::Mp4);
    }
    Sniffed::Unknown
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A valid PNG head of `width` × `height` pixels, 8-bit RGBA, with its IHDR checksum,
    /// followed by `chunks` and an `IEND` chunk. Not a picture anyone can view: there is no
    /// image data, which nothing here reads.
    pub(crate) fn png_bytes(width: u32, height: u32, chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1A\n".to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let start = bytes.len();
            bytes.extend_from_slice(kind);
            bytes.extend_from_slice(data);
            let crc = crc32(&bytes[start..]);
            bytes.extend_from_slice(&crc.to_be_bytes());
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        chunk(b"IHDR", &ihdr);
        for (kind, data) in chunks {
            chunk(kind, data);
        }
        chunk(b"IEND", &[]);
        bytes
    }

    fn sniff_all(bytes: &[u8]) -> Sniffed {
        sniff(bytes, bytes.len() as u64)
    }

    #[test]
    fn the_checksum_of_png_chunks_is_the_published_crc32() {
        // The CRC-32 of "123456789" and of the IEND chunk type, as published.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }

    #[test]
    fn a_png_states_its_size_and_whether_it_carries_exif() {
        let plain = png_bytes(32, 16, &[]);
        assert_eq!(
            sniff_all(&plain),
            Sniffed::Media(Head {
                format: MediaFormat::Png,
                size: Some((32, 16)),
                details: Some(PhotoDetails::NoneFound),
            })
        );
        let with_exif = png_bytes(1, 1, &[(b"tEXt", b"Comment\0hi"), (b"eXIf", b"MM\0*")]);
        assert!(matches!(
            sniff_all(&with_exif),
            Sniffed::Media(Head {
                details: Some(PhotoDetails::Found),
                ..
            })
        ));
        let with_xmp = png_bytes(1, 1, &[(b"iTXt", b"XML:com.adobe.xmp\0\0\0\0\0<x/>")]);
        assert!(matches!(
            sniff_all(&with_xmp),
            Sniffed::Media(Head {
                details: Some(PhotoDetails::Found),
                ..
            })
        ));
        // Cut before IEND: whether a block follows cannot be told.
        let cut = &plain[..plain.len() - 12];
        assert!(matches!(
            sniff(cut, 1 << 20),
            Sniffed::Media(Head {
                details: Some(PhotoDetails::NotChecked),
                ..
            })
        ));
    }

    #[test]
    fn a_png_with_the_largest_sides_is_stated_and_nothing_is_allocated_for_it() {
        let huge = png_bytes(PNG_MAX_SIDE, PNG_MAX_SIDE, &[]);
        assert!(matches!(
            sniff_all(&huge),
            Sniffed::Media(Head {
                size: Some((PNG_MAX_SIDE, PNG_MAX_SIDE)),
                ..
            })
        ));
    }

    #[test]
    fn a_damaged_png_head_is_damaged_and_never_something_else() {
        let valid = png_bytes(4, 4, &[]);
        // Every cut of the head before the end of IHDR.
        for end in 4..33 {
            assert_eq!(
                sniff_all(&valid[..end]),
                Sniffed::Damaged(MediaFormat::Png),
                "{end}"
            );
        }
        // Every single changed byte of IHDR, its length, type, values and checksum.
        for at in 8..33 {
            for flip in [0x01_u8, 0x80] {
                let mut changed = valid.clone();
                changed[at] ^= flip;
                assert_eq!(
                    sniff_all(&changed),
                    Sniffed::Damaged(MediaFormat::Png),
                    "byte {at} ^ {flip:#x}"
                );
            }
        }
        // Too wide, zero high, with a correct checksum all the same.
        for (width, height) in [(PNG_MAX_SIDE + 1, 1_u32), (u32::MAX, 1), (1, 0), (0, 1)] {
            let mut bytes = png_bytes(1, 1, &[]);
            bytes[16..20].copy_from_slice(&width.to_be_bytes());
            bytes[20..24].copy_from_slice(&height.to_be_bytes());
            let crc = crc32(&bytes[12..29]);
            bytes[29..33].copy_from_slice(&crc.to_be_bytes());
            assert_eq!(
                sniff_all(&bytes),
                Sniffed::Damaged(MediaFormat::Png),
                "{width} x {height}"
            );
        }
    }

    #[test]
    fn chunk_lengths_that_point_anywhere_end_the_walk_without_reading_there() {
        let mut bytes = png_bytes(2, 2, &[]);
        // The IEND chunk claims the largest length: the walk stops, nothing is read.
        let iend = bytes.len() - 12;
        bytes[iend..iend + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        bytes[iend + 4..iend + 8].copy_from_slice(b"zzzz");
        assert!(matches!(
            sniff_all(&bytes),
            Sniffed::Media(Head {
                details: Some(PhotoDetails::NotChecked),
                ..
            })
        ));
        // A chain of empty chunks as long as the head: the walk is linear and ends.
        let mut long = png_bytes(2, 2, &[]);
        long.truncate(33);
        while long.len() < HEAD_BYTES * 2 {
            long.extend_from_slice(b"\0\0\0\0abcd\0\0\0\0");
        }
        assert!(matches!(sniff_all(&long), Sniffed::Media(_)));
    }

    #[test]
    fn a_jpeg_is_told_by_its_start_and_its_exif_segment_is_found() {
        let jfif = b"\xFF\xD8\xFF\xE0\x00\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\xFF\xDA\x00\x02";
        assert_eq!(
            sniff_all(jfif),
            Sniffed::Media(Head {
                format: MediaFormat::Jpeg,
                size: None,
                details: Some(PhotoDetails::NoneFound),
            })
        );
        let mut exif =
            b"\xFF\xD8\xFF\xE0\x00\x04ab\xFF\xFF\xE1\x00\x10Exif\0\0MM\0*\0\0\0\x08".to_vec();
        exif.extend_from_slice(b"\xFF\xDA\x00\x02");
        assert!(matches!(
            sniff_all(&exif),
            Sniffed::Media(Head {
                details: Some(PhotoDetails::Found),
                ..
            })
        ));
        // A segment that claims more than the head holds: not checked, no read beyond.
        let long = b"\xFF\xD8\xFF\xE0\xFF\xFFshort";
        assert!(matches!(
            sniff_all(long),
            Sniffed::Media(Head {
                details: Some(PhotoDetails::NotChecked),
                ..
            })
        ));
        for broken in [
            &b"\xFF\xD8\xFF"[..],
            b"\xFF\xD8\xFF\xD9",
            b"\xFF\xD8\xFF\x00",
        ] {
            assert_eq!(
                sniff_all(broken),
                Sniffed::Damaged(MediaFormat::Jpeg),
                "{broken:?}"
            );
        }
    }

    #[test]
    fn sound_video_and_other_pictures_are_told_by_their_heads() {
        let mut wav = b"RIFF\x24\0\0\0WAVEfmt ".to_vec();
        wav.resize(44, 0);
        assert!(matches!(
            sniff_all(&wav),
            Sniffed::Media(Head {
                format: MediaFormat::Wav,
                details: None,
                ..
            })
        ));
        // A RIFF size beyond the file is damaged.
        assert_eq!(sniff(&wav, 20), Sniffed::Damaged(MediaFormat::Wav));
        let flac = b"fLaC\x80\0\0\x22";
        assert!(matches!(
            sniff_all(flac),
            Sniffed::Media(Head {
                format: MediaFormat::Flac,
                ..
            })
        ));
        assert_eq!(
            sniff_all(b"fLaC\0\0\0\x10"),
            Sniffed::Damaged(MediaFormat::Flac)
        );
        assert!(matches!(
            sniff_all(b"ID3\x04\0\0\0\0\x01\x7F"),
            Sniffed::Media(Head {
                format: MediaFormat::Mp3,
                ..
            })
        ));
        assert_eq!(
            sniff_all(b"ID3\x04\0\0\0\0\x01\x80"),
            Sniffed::Damaged(MediaFormat::Mp3)
        );
        let mut ogg = b"OggS\0\x02".to_vec();
        ogg.resize(26, 0);
        ogg.push(1);
        ogg.push(30);
        ogg.extend_from_slice(b"OpusHead\x01");
        assert!(matches!(
            sniff_all(&ogg),
            Sniffed::Media(Head {
                format: MediaFormat::Ogg,
                ..
            })
        ));
        let theora_at = ogg.len() - 9;
        ogg[theora_at..].copy_from_slice(b"\x80theora\0\0");
        assert_eq!(sniff_all(&ogg), Sniffed::Unknown);
        let iso = |brand: &[u8; 4]| {
            let mut bytes = b"\0\0\0\x18ftyp".to_vec();
            bytes.extend_from_slice(brand);
            bytes.extend_from_slice(b"\0\0\0\0isommp41");
            sniff_all(&bytes)
        };
        assert!(matches!(
            iso(b"mp42"),
            Sniffed::Media(Head {
                format: MediaFormat::Mp4,
                ..
            })
        ));
        assert!(matches!(
            iso(b"qt  "),
            Sniffed::Media(Head {
                format: MediaFormat::Mp4,
                ..
            })
        ));
        assert!(matches!(
            iso(b"M4A "),
            Sniffed::Media(Head {
                format: MediaFormat::M4a,
                ..
            })
        ));
        assert!(matches!(
            iso(b"heic"),
            Sniffed::Media(Head {
                format: MediaFormat::Heif,
                details: Some(PhotoDetails::NotChecked),
                ..
            })
        ));
        assert!(matches!(
            iso(b"avif"),
            Sniffed::Media(Head {
                format: MediaFormat::Avif,
                ..
            })
        ));
        assert_eq!(iso(b"zzzz"), Sniffed::Unknown);
        assert!(matches!(
            sniff_all(b"GIF89a\x01\0\x01\0\0\0\0"),
            Sniffed::Media(Head {
                format: MediaFormat::Gif,
                ..
            })
        ));
        assert_eq!(sniff_all(b"GIF89a\x01"), Sniffed::Damaged(MediaFormat::Gif));
        let mut webp = b"RIFF\x1A\0\0\0WEBPVP8X\x0A\0\0\0\x08\0\0\0".to_vec();
        webp.resize(34, 0);
        assert!(matches!(
            sniff_all(&webp),
            Sniffed::Media(Head {
                format: MediaFormat::Webp,
                details: Some(PhotoDetails::Found),
                ..
            })
        ));
        webp[20] = 0x10;
        assert!(matches!(
            sniff_all(&webp),
            Sniffed::Media(Head {
                details: Some(PhotoDetails::NoneFound),
                ..
            })
        ));
    }

    fn details_of(bytes: &[u8]) -> Option<PhotoDetails> {
        match sniff_all(bytes) {
            Sniffed::Media(head) => head.details,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_png_text_chunk_is_told_by_its_keyword() {
        for (keyword, details) in [
            ("Raw profile type exif", PhotoDetails::Found),
            ("Raw profile type APP1", PhotoDetails::Found),
            ("Raw profile type iptc", PhotoDetails::Found),
            ("Raw profile type 8bim", PhotoDetails::Found),
            ("Raw profile type xmp", PhotoDetails::Found),
            ("XML:com.adobe.xmp", PhotoDetails::Found),
            ("Raw profile type icc", PhotoDetails::NoneFound),
            ("Raw profile", PhotoDetails::NoneFound),
            ("Comment", PhotoDetails::NoneFound),
        ] {
            let data = format!("{keyword}\0text");
            for kind in [b"tEXt", b"zTXt", b"iTXt"] {
                let bytes = png_bytes(1, 1, &[(kind, data.as_bytes())]);
                assert_eq!(details_of(&bytes), Some(details), "{keyword}");
            }
        }
    }

    #[test]
    fn a_photoshop_segment_counts_only_with_details_in_it() {
        for (resource, details) in [
            (b"8BIM\x04\x04", PhotoDetails::Found),
            (b"8BIM\x04\x22", PhotoDetails::Found),
            (b"8BIM\x04\x24", PhotoDetails::Found),
            // The resolution for printing.
            (b"8BIM\x03\xED", PhotoDetails::NoneFound),
        ] {
            let mut bytes = b"\xFF\xD8\xFF\xED\x00\x16Photoshop 3.0\0".to_vec();
            bytes.extend_from_slice(resource);
            // The same bytes behind the segment are not part of it.
            bytes.extend_from_slice(b"\xFF\xDA\x00\x028BIM\x04\x04");
            assert_eq!(details_of(&bytes), Some(details), "{resource:?}");
        }
    }

    #[test]
    fn the_chunks_of_a_webp_are_walked_to_the_end_of_its_container() {
        type Chunk<'a> = (&'a [u8; 4], &'a [u8]);
        let webp = |chunks: &[Chunk<'_>]| {
            let mut body = b"WEBP".to_vec();
            for (kind, data) in chunks {
                body.extend_from_slice(*kind);
                body.extend_from_slice(&(data.len() as u32).to_le_bytes());
                body.extend_from_slice(data);
                body.resize(body.len().next_multiple_of(2), 0);
            }
            let mut bytes = b"RIFF".to_vec();
            bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&body);
            bytes
        };
        let picture: Chunk<'_> = (b"VP8 ", b"odd");
        let large = vec![0; HEAD_BYTES * 2];
        let filling: Chunk<'_> = (b"VP8L", &large);
        let exif: Chunk<'_> = (b"EXIF", b"MM");
        let xmp: Chunk<'_> = (b"XMP ", b"<x/>");
        for (chunks, details) in [
            (vec![picture], PhotoDetails::NoneFound),
            (vec![picture, exif], PhotoDetails::Found),
            (vec![picture, xmp], PhotoDetails::Found),
            // The picture fills the container: nothing can follow it.
            (vec![filling], PhotoDetails::NoneFound),
            // Something follows behind the part that is looked at.
            (vec![filling, exif], PhotoDetails::NotChecked),
        ] {
            let found = details_of(&webp(&chunks));
            assert_eq!(found, Some(details), "{} chunks", chunks.len());
        }
    }

    #[test]
    fn programs_and_unknown_bytes_are_never_media() {
        for program in [
            &b"MZ\x90\0\x03\0\0\0"[..],
            b"\x7FELF\x02\x01\x01",
            b"\xCF\xFA\xED\xFE\x07\0\0\x01",
            b"\xCA\xFE\xBA\xBE\0\0",
            b"#!/bin/sh\necho hi\n",
        ] {
            assert_eq!(sniff_all(program), Sniffed::Executable, "{program:?}");
        }
        for other in [
            &b"hello, this is text"[..],
            b"PK\x03\x04zip",
            b"%PDF-1.7",
            b"\0\0\0\0\0\0\0\0",
            b"",
        ] {
            assert_eq!(sniff_all(other), Sniffed::Unknown, "{other:?}");
        }
    }

    #[test]
    fn any_bytes_give_an_answer_without_panic() {
        // Bytes from a fixed generator, and every head that starts like a known format
        // followed by them, at every length up to 96 bytes.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state & 0xFF) as u8
        };
        let starts: [&[u8]; 12] = [
            b"",
            b"\x89PNG\r\n\x1A\n\0\0\0\x0DIHDR",
            b"\xFF\xD8\xFF\xE1",
            b"GIF89a",
            b"RIFF\xFF\xFF\xFF\xFFWEBPVP8X",
            b"RIFF\xFF\xFF\xFF\xFFWAVE",
            b"fLaC",
            b"ID3\x03",
            b"OggS\0\0",
            b"\xFF\xFF\xFF\xFCftypisom",
            b"\0\0\0\x10ftyp",
            b"MZ",
        ];
        for start in starts {
            for length in 0..96 {
                let mut bytes = start.to_vec();
                bytes.extend((0..length).map(|_| noise()));
                for size in [0, bytes.len() as u64, u64::MAX] {
                    let _ = sniff(&bytes, size);
                }
            }
        }
        // A head larger than HEAD_BYTES is looked at only up to it.
        let mut big = png_bytes(3, 3, &[]);
        big.truncate(33);
        big.resize(HEAD_BYTES * 4, 0);
        assert!(matches!(sniff_all(&big), Sniffed::Media(_)));
    }

    #[test]
    fn extensions_are_compared_without_case() {
        assert!(MediaFormat::Jpeg.fits_extension("JPG"));
        assert!(MediaFormat::Jpeg.fits_extension("jpeg"));
        assert!(!MediaFormat::Png.fits_extension("jpg"));
        assert!(MediaFormat::Mp4.fits_extension("MOV"));
        for format in MediaFormat::ALL {
            assert!(format.fits_extension(format.extension()), "{format:?}");
            assert_eq!(
                MediaFormat::from_extension(format.extension()),
                Some(format)
            );
        }
    }
}
