//! Use dense PDF CIDs for the characters in the document. Separate
//! CIDToGIDMap and ToUnicode maps preserve text even for aliased glyphs.
use lopdf::{Document, Object, ObjectId, Stream, StringFormat, dictionary};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use ttf_parser::Face;

// Redistributed unmodified under SIL OFL 1.1. See velo-game/assets/fonts/OFL.txt.
const SMILEY: &[u8] = include_bytes!("../../../velo-game/assets/fonts/SmileySans-Oblique.ttf");

pub(super) enum Encoding {
    Ascii,
    Unicode(BTreeMap<char, u16>),
}

impl Encoding {
    pub(super) fn register(
        doc: &mut Document,
        chars: impl Iterator<Item = char>,
    ) -> io::Result<(ObjectId, Self)> {
        let letters: BTreeSet<_> = chars.collect();
        if letters.iter().any(|ch| ch.is_control()) {
            return Err(io::Error::other(
                "unsupported control character in PDF text",
            ));
        }
        if letters.iter().all(char::is_ascii) {
            let id = doc.add_object(dictionary! {
                "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding",
            });
            return Ok((id, Self::Ascii));
        }

        let face = Face::parse(SMILEY, 0).map_err(io::Error::other)?;
        let units = |v: i32| (v as f64 * 1000.0 / f64::from(face.units_per_em())).round() as i64;
        let mut cids = BTreeMap::new();
        let mut glyphs = vec![0, 0]; // CID 0 is .notdef.
        let mut widths = Vec::new();
        for ch in letters {
            let glyph = face
                .glyph_index(ch)
                .ok_or_else(|| io::Error::other(format!("no PDF glyph for {ch:?}")))?;
            let cid = u16::try_from(cids.len() + 1).map_err(io::Error::other)?;
            cids.insert(ch, cid);
            glyphs.extend(glyph.0.to_be_bytes());
            let width = face.glyph_hor_advance(glyph).unwrap_or(face.units_per_em());
            widths.push(Object::Integer(units(width.into())));
        }
        let name = "SmileySans-Oblique";
        let bbox = face.global_bounding_box();
        let bounds = [bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max]
            .map(|v| Object::Integer(units(v.into())))
            .to_vec();
        let file = doc.add_object(Stream::new(
            dictionary! { "Length1" => SMILEY.len() as i64 },
            SMILEY.to_vec(),
        ));
        let descriptor = doc.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => name, "Flags" => 68,
            "FontBBox" => bounds, "ItalicAngle" => face.italic_angle(),
            "Ascent" => units(face.ascender().into()), "Descent" => units(face.descender().into()),
            "CapHeight" => units(face.capital_height().unwrap_or(face.ascender()).into()),
            "StemV" => 80, "FontFile2" => file,
        });
        let mapping = doc.add_object(Stream::new(dictionary! {}, glyphs));
        let descendant = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => name,
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"),
                "Supplement" => 0,
            },
            "FontDescriptor" => descriptor, "CIDToGIDMap" => mapping,
            "W" => vec![1.into(), Object::Array(widths)],
        });
        let unicode = doc.add_object(Stream::new(dictionary! {}, to_unicode(&cids)?));
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => name, "Encoding" => "Identity-H",
            "DescendantFonts" => vec![Object::Reference(descendant)], "ToUnicode" => unicode,
        });
        Ok((font, Self::Unicode(cids)))
    }

    pub(super) fn encode(&self, text: &str) -> Object {
        let bytes = match self {
            Self::Ascii => text.as_bytes().to_vec(),
            Self::Unicode(cids) => text
                .chars()
                .flat_map(|ch| cids[&ch].to_be_bytes())
                .collect(),
        };
        Object::String(bytes, StringFormat::Hexadecimal)
    }
}

fn to_unicode(cids: &BTreeMap<char, u16>) -> io::Result<Vec<u8>> {
    let mut data = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
        /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
        /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
        1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n"
        .to_vec();
    let mut entries = cids.iter();
    while entries.len() > 0 {
        let count = entries.len().min(100);
        writeln!(data, "{count} beginbfchar")?;
        for (&ch, cid) in entries.by_ref().take(count) {
            write!(data, "<{cid:04X}> <")?;
            for unit in ch.encode_utf16(&mut [0; 2]) {
                write!(data, "{unit:04X}")?;
            }
            writeln!(data, ">")?;
        }
        writeln!(data, "endbfchar")?;
    }
    data.extend_from_slice(b"endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    Ok(data)
}
