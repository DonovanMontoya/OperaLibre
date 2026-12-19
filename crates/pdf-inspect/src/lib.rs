//! Bounded PDF page, text, and image inspection for companion classification.

mod cmap;
mod content;
mod document;
mod filters;
mod lexer;

pub use content::count_text;

/// Bounds applied while loading and sampling a PDF document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum decompressed bytes permitted for each xref stream and the aggregate object stream cache.
    pub max_load_decompressed_bytes: usize,
    /// Maximum decompressed bytes permitted across content streams and CMaps on one sampled page.
    pub max_page_decompressed_bytes: usize,
    /// Maximum number of pages sampled evenly across the document.
    pub max_sample_pages: usize,
}

/// Summary extracted from a PDF document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inspection {
    /// Exact number of pages in the PDF page tree.
    pub page_count: u32,
    /// Whitespace-normalized text character count, scaled from sampled pages.
    pub text_characters: u64,
    /// Image XObject (plus inline image) count, scaled from sampled pages.
    pub image_count: u32,
    /// Number of pages actually sampled.
    pub sampled_pages: usize,
}

/// Failure loading a PDF structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidPdf,
    Encrypted,
    DecompressionLimitExceeded,
}

/// A parsed PDF document handle ready for page inspection.
pub struct PdfDocument<'a> {
    inner: document::Document<'a>,
}

impl<'a> PdfDocument<'a> {
    /// Parses cross-reference tables/streams and validates the document catalog.
    /// Individual object streams inflating past `max_load_decompressed_bytes` are
    /// dropped without failing the rest of the document.
    pub fn load(bytes: &'a [u8], max_load_decompressed_bytes: usize) -> Result<Self, Error> {
        Ok(Self {
            inner: document::Document::load(bytes, max_load_decompressed_bytes)?,
        })
    }

    /// Returns whether object `(number, generation)` is present and readable.
    pub fn has_object(&self, id: (u32, u16)) -> bool {
        self.inner.has_object(id)
    }

    /// Samples up to `limits.max_sample_pages` pages evenly across the document and
    /// scales text character and image counts to the full page count.
    pub fn inspect(&self, limits: Limits) -> Inspection {
        let pages = self.inner.collect_pages();
        let page_count = pages.len();
        if page_count == 0 {
            return Inspection {
                page_count: 0,
                text_characters: 0,
                image_count: 0,
                sampled_pages: 0,
            };
        }
        let sample_count = page_count.min(limits.max_sample_pages.max(1));
        let mut sampled_text: u64 = 0;
        let mut sampled_images: u64 = 0;
        let mut sampled = 0usize;
        for sample in 0..sample_count {
            let page_index = (sample * page_count) / sample_count;
            let Some(page) = self.inner.sample_page(pages[page_index]) else {
                continue;
            };
            sampled += 1;
            let stats =
                content::inspect_page(&self.inner, &page, limits.max_page_decompressed_bytes);
            sampled_text = sampled_text.saturating_add(stats.text_characters);
            sampled_images = sampled_images.saturating_add(stats.image_count);
        }
        let scale = if sampled > 0 {
            page_count as f64 / sampled as f64
        } else {
            0.0
        };
        Inspection {
            page_count: u32::try_from(page_count).unwrap_or(u32::MAX),
            text_characters: (sampled_text as f64 * scale).round() as u64,
            image_count: (sampled_images as f64 * scale).round() as u32,
            sampled_pages: sampled,
        }
    }
}

/// Loads and inspects a PDF document in one call.
pub fn inspect(bytes: &[u8], limits: Limits) -> Result<Inspection, Error> {
    let doc = PdfDocument::load(bytes, limits.max_load_decompressed_bytes)?;
    Ok(doc.inspect(limits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;

    const DEFAULT_LIMITS: Limits = Limits {
        max_load_decompressed_bytes: 32 * 1024 * 1024,
        max_page_decompressed_bytes: 8 * 1024 * 1024,
        max_sample_pages: 24,
    };

    fn zlib_compress(data: &[u8]) -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn stream_obj(extra_dict: &str, data: &[u8]) -> Vec<u8> {
        let mut body = format!("<<{extra_dict} /Length {}>>\nstream\n", data.len()).into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        body
    }

    fn build_classic_pdf(objects: &[Vec<u8>], root_id: usize) -> Vec<u8> {
        let mut bytes = b"%PDF-1.5\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for (idx, body) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            bytes.extend_from_slice(format!("{} 0 obj\n", idx + 1).as_bytes());
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = bytes.len();
        let size = objects.len() + 1;
        bytes.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
        for off in offsets {
            bytes.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        bytes.extend_from_slice(
            format!(
                "trailer\n<</Size {size} /Root {root_id} 0 R>>\nstartxref\n{xref_offset}\n%%EOF\n"
            )
            .as_bytes(),
        );
        bytes
    }

    #[test]
    fn classic_pdf_text_and_images_and_flate_contents() {
        let flate_content = zlib_compress(
            b"BT /F1 12 Tf 72 700 Td [(Hello) -220 (world)] TJ 0 -14 Td (Second line) Tj ET",
        );
        let pdf = build_classic_pdf(
            &[
                b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
                b"<</Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /Resources <</Font <</F1 5 0 R>>>>>>"
                    .to_vec(),
                // Page 1 inherits /Resources /Font from parent /Pages!
                b"<</Type /Page /Parent 2 0 R /Contents [6 0 R]>>".to_vec(),
                // Page 2 has an image XObject
                b"<</Type /Page /Parent 2 0 R /Resources <</XObject <</Im1 7 0 R>>>> /Contents 8 0 R>>"
                    .to_vec(),
                b"<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>".to_vec(),
                stream_obj("/Filter /FlateDecode", &flate_content),
                stream_obj(
                    "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
                    &[0, 255, 255, 0],
                ),
                stream_obj("", b"q 100 0 0 100 0 0 cm /Im1 Do Q"),
            ],
            1,
        );
        let info = inspect(&pdf, DEFAULT_LIMITS).unwrap();
        assert_eq!(info.page_count, 2);
        assert_eq!(info.image_count, 1);
        assert_eq!(info.text_characters, count_text("Hello world Second line"));
    }

    #[test]
    fn to_unicode_cmap_decodes_identity_h_cid_text() {
        let cmap = zlib_compress(
            b"/CIDInit /ProcSet findresource begin\n\
              begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
              beginbfchar\n<0001> <0041>\n<0002> <0020>\nendbfchar\n\
              beginbfrange\n<0010> <0014> <0061>\nendbfrange\n\
              endcmap",
        );
        // <0001 0010 0011 0002 0012 0013 0014> -> "Aab cde"
        let content = b"BT /F1 12 Tf <0001001000110002001200130014> Tj ET";
        let pdf = build_classic_pdf(
            &[
                b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
                b"<</Type /Pages /Kids [3 0 R] /Count 1>>".to_vec(),
                b"<</Type /Page /Parent 2 0 R /Resources <</Font <</F1 4 0 R>>>> /Contents 6 0 R>>"
                    .to_vec(),
                b"<</Type /Font /Subtype /Type0 /Encoding /Identity-H /ToUnicode 5 0 R>>".to_vec(),
                stream_obj("/Filter /FlateDecode", &cmap),
                stream_obj("", content),
            ],
            1,
        );
        let info = inspect(&pdf, DEFAULT_LIMITS).unwrap();
        assert_eq!(info.page_count, 1);
        assert_eq!(info.text_characters, count_text("Aab cde"));
    }

    #[test]
    fn xref_stream_with_png_predictor_and_obj_stm_is_parsed() {
        // Put Page (obj 3) and Font (obj 4) inside compressed ObjStm (obj 5),
        // referenced via a PDF 1.5 XRef stream (obj 6) with PNG Up predictor (12).
        let obj3 =
            b"<</Type /Page /Parent 2 0 R /Resources <</Font <</F1 4 0 R>>>> /Contents 7 0 R>>";
        let obj4 = b"<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>";
        let header = format!("3 0 4 {} ", obj3.len());
        let mut objstm_plain = header.as_bytes().to_vec();
        objstm_plain.extend_from_slice(obj3);
        objstm_plain.extend_from_slice(obj4);
        let objstm_compressed = zlib_compress(&objstm_plain);

        let mut bytes = b"%PDF-1.5\n".to_vec();
        let mut offsets: Vec<(u32, usize)> = Vec::new();
        let mut push_obj = |num: u32, body: &[u8]| {
            offsets.push((num, bytes.len()));
            bytes.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(b"\nendobj\n");
        };

        push_obj(1, b"<</Type /Catalog /Pages 2 0 R>>");
        push_obj(2, b"<</Type /Pages /Kids [3 0 R] /Count 1>>");
        push_obj(
            5,
            &stream_obj(
                &format!(
                    "/Type /ObjStm /N 2 /First {} /Filter /FlateDecode",
                    header.len()
                ),
                &objstm_compressed,
            ),
        );
        push_obj(
            7,
            &stream_obj("", b"BT /F1 12 Tf (Compressed page text) Tj ET"),
        );

        let xref_offset = bytes.len();
        let off_map: std::collections::HashMap<u32, usize> = offsets.into_iter().collect();
        // Entries for object numbers 0..=7, /W [1 4 1] (6 bytes per row).
        let rows: [[u8; 6]; 8] = [
            [0, 0, 0, 0, 0, 255],
            {
                let o = (off_map[&1] as u32).to_be_bytes();
                [1, o[0], o[1], o[2], o[3], 0]
            },
            {
                let o = (off_map[&2] as u32).to_be_bytes();
                [1, o[0], o[1], o[2], o[3], 0]
            },
            [2, 0, 0, 0, 5, 0], // obj 3 in ObjStm 5 index 0
            [2, 0, 0, 0, 5, 1], // obj 4 in ObjStm 5 index 1
            {
                let o = (off_map[&5] as u32).to_be_bytes();
                [1, o[0], o[1], o[2], o[3], 0]
            },
            {
                let o = (xref_offset as u32).to_be_bytes();
                [1, o[0], o[1], o[2], o[3], 0]
            },
            {
                let o = (off_map[&7] as u32).to_be_bytes();
                [1, o[0], o[1], o[2], o[3], 0]
            },
        ];
        // Apply PNG Up predictor (filter byte = 2) per row.
        let mut predicted = Vec::new();
        let mut prev = [0u8; 6];
        for row in rows {
            predicted.push(2);
            for i in 0..6 {
                predicted.push(row[i].wrapping_sub(prev[i]));
            }
            prev = row;
        }
        let xref_compressed = zlib_compress(&predicted);
        let xref_body = stream_obj(
            "/Type /XRef /Size 8 /Root 1 0 R /W [1 4 1] /Filter /FlateDecode /DecodeParms <</Predictor 12 /Columns 6>>",
            &xref_compressed,
        );
        bytes.extend_from_slice(b"6 0 obj\n");
        bytes.extend_from_slice(&xref_body);
        bytes.extend_from_slice(b"\nendobj\n");
        bytes.extend_from_slice(format!("startxref\n{xref_offset}\n%%EOF\n").as_bytes());

        let info = inspect(&bytes, DEFAULT_LIMITS).unwrap();
        assert_eq!(info.page_count, 1);
        assert_eq!(info.text_characters, count_text("Compressed page text"));

        // A hybrid table lists compressed objects as free placeholders.
        let table = bytes.len();
        bytes.extend_from_slice(format!("xref\n3 2\n0000000000 00000 f \n0000000000 00000 f \ntrailer\n<< /Size 8 /Root 1 0 R /XRefStm {xref_offset} >>\nstartxref\n{table}\n%%EOF\n").as_bytes());
        assert_eq!(inspect(&bytes, DEFAULT_LIMITS).unwrap(), info);
        let latest = bytes.len();
        bytes.extend_from_slice(format!("xref\n3 1\n0000000000 00001 f \ntrailer\n<< /Size 8 /Prev {table} >>\nstartxref\n{latest}\n%%EOF\n").as_bytes());
        assert_eq!(inspect(&bytes, DEFAULT_LIMITS).unwrap().page_count, 0);
    }

    #[test]
    fn form_xobject_cycles_and_nested_images_and_text_are_handled_safely() {
        let pdf = build_classic_pdf(
            &[
                b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
                b"<</Type /Pages /Kids [3 0 R] /Count 1>>".to_vec(),
                b"<</Type /Page /Parent 2 0 R /Resources <</XObject <</Fm1 4 0 R>>>> /Contents 6 0 R>>"
                    .to_vec(),
                // Form XObject references both an image AND itself (cycle!)
                stream_obj(
                    "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources <</XObject <</Im1 5 0 R /Loop 4 0 R>>>>",
                    b"BT (Caption inside form) Tj ET /Loop Do",
                ),
                stream_obj(
                    "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
                    &[128],
                ),
                stream_obj("", b"/Fm1 Do"),
            ],
            1,
        );
        let info = inspect(&pdf, DEFAULT_LIMITS).unwrap();
        assert_eq!(info.page_count, 1);
        assert_eq!(info.image_count, 1);
        assert_eq!(info.text_characters, count_text("Caption inside form"));
    }

    #[test]
    fn encrypted_pdf_returns_encrypted_error() {
        let mut pdf = build_classic_pdf(
            &[
                b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
                b"<</Type /Pages /Kids [] /Count 0>>".to_vec(),
            ],
            1,
        );
        let trailer_pos = lexer::find_bytes(&pdf, b"/Root 1 0 R>>").unwrap();
        pdf.splice(
            trailer_pos..trailer_pos + b"/Root 1 0 R>>".len(),
            b"/Root 1 0 R /Encrypt <</Filter /Standard>>>>"
                .iter()
                .copied(),
        );
        assert_eq!(inspect(&pdf, DEFAULT_LIMITS), Err(Error::Encrypted));
    }

    #[test]
    fn decompression_bomb_in_content_stream_is_bounded() {
        let bomb = zlib_compress(&vec![b'A'; 256 * 1024]);
        let pdf = build_classic_pdf(
            &[
                b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
                b"<</Type /Pages /Kids [3 0 R] /Count 1>>".to_vec(),
                b"<</Type /Page /Parent 2 0 R /Contents 4 0 R>>".to_vec(),
                stream_obj("/Filter /FlateDecode", &bomb),
            ],
            1,
        );
        let limits = Limits {
            max_load_decompressed_bytes: 64 * 1024,
            max_page_decompressed_bytes: 32 * 1024,
            max_sample_pages: 24,
        };
        let info = inspect(&pdf, limits).unwrap();
        assert_eq!(info.page_count, 1);
        assert_eq!(info.text_characters, 0);
    }

    #[test]
    fn page_tree_cycle_terminates_cleanly() {
        let pdf = build_classic_pdf(
            &[
                b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
                b"<</Type /Pages /Kids [2 0 R 3 0 R] /Count 1>>".to_vec(),
                b"<</Type /Page /Parent 2 0 R /Contents 4 0 R>>".to_vec(),
                stream_obj("", b"BT (Valid page) Tj ET"),
            ],
            1,
        );
        let info = inspect(&pdf, DEFAULT_LIMITS).unwrap();
        assert_eq!(info.page_count, 1);
        assert_eq!(info.text_characters, count_text("Valid page"));
    }

    #[test]
    fn ascii85_and_asciihex_and_inline_image_work() {
        // ASCIIHex for `BT (Hi) Tj ET`
        let hex_content = b"4254202848692920546a204554>";
        let inline_img = b"BI /W 1 /H 1 /CS /G /BPC 8 ID \x00\xFF EI BT (After) Tj ET";
        let pdf = build_classic_pdf(
            &[
                b"<</Type /Catalog /Pages 2 0 R>>".to_vec(),
                b"<</Type /Pages /Kids [3 0 R] /Count 1>>".to_vec(),
                b"<</Type /Page /Parent 2 0 R /Contents [4 0 R 5 0 R]>>".to_vec(),
                stream_obj("/Filter /ASCIIHexDecode", hex_content),
                stream_obj("", inline_img),
            ],
            1,
        );
        let info = inspect(&pdf, DEFAULT_LIMITS).unwrap();
        assert_eq!(info.page_count, 1);
        assert_eq!(info.image_count, 1);
        assert_eq!(info.text_characters, count_text("Hi After"));
    }

    #[test]
    fn object_stream_ranges_and_cache_are_bounded() {
        let pdf = build_classic_pdf(
            &[
                b"<< /Type /Catalog >>".to_vec(),
                stream_obj("/Type /ObjStm /N 2 /First 8", b"7 0 8 0 (duplicate)"),
                stream_obj("/Type /ObjStm /N 1 /First 4", b"9 0 (hello)"),
            ],
            1,
        );
        let doc = PdfDocument::load(&pdf, 4096).unwrap();
        assert!(!doc.has_object((7, 0)));
        assert!(doc.has_object((9, 0)));
        assert!(!PdfDocument::load(&pdf, 100).unwrap().has_object((9, 0)));
    }

    #[test]
    fn explicitly_freed_objects_stay_deleted() {
        let mut pdf = build_classic_pdf(
            &[
                b"<< /Type /Catalog >>".to_vec(),
                stream_obj("/Type /ObjStm /N 1 /First 4", b"7 0 (old)"),
            ],
            1,
        );
        let prev = String::from_utf8_lossy(&pdf)
            .rsplit("startxref")
            .next()
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .to_owned();
        let offset = pdf.len();
        pdf.extend_from_slice(format!("xref\n7 1\n0000000000 00001 f \ntrailer\n<< /Size 8 /Prev {prev} >>\nstartxref\n{offset}\n%%EOF\n").as_bytes());
        assert!(!PdfDocument::load(&pdf, 4096).unwrap().has_object((7, 0)));
    }
}
