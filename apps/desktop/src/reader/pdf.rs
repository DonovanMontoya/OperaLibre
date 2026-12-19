//! Render just the chosen page. Core Graphics releases all document state on the worker.
use anyhow::{Result, ensure};
use std::ffi::c_void;
type Ref = *mut c_void;
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}
#[repr(C)]
struct Transform {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    tx: f64,
    ty: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDataProviderCreateWithData(
        info: Ref,
        data: *const u8,
        len: usize,
        release: Option<unsafe extern "C" fn(Ref, *const u8, usize)>,
    ) -> Ref;
    fn CGDataProviderRelease(provider: Ref);
    fn CGPDFDocumentCreateWithProvider(provider: Ref) -> Ref;
    fn CGPDFDocumentGetNumberOfPages(pdf: Ref) -> usize;
    fn CGPDFDocumentGetPage(pdf: Ref, page: usize) -> Ref;
    fn CGPDFDocumentRelease(pdf: Ref);
    fn CGPDFPageGetBoxRect(page: Ref, which: i32) -> Rect;
    fn CGPDFPageGetRotationAngle(page: Ref) -> i32;
    fn CGPDFPageGetDrawingTransform(
        page: Ref,
        which: i32,
        rect: Rect,
        rotation: i32,
        aspect: bool,
    ) -> Transform;
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGColorSpaceRelease(color: Ref);
    fn CGBitmapContextCreate(
        data: *mut u8,
        width: usize,
        height: usize,
        bits: usize,
        stride: usize,
        space: Ref,
        flags: u32,
    ) -> Ref;
    fn CGContextConcatCTM(ctx: Ref, matrix: Transform);
    fn CGContextDrawPDFPage(ctx: Ref, page: Ref);
    fn CGContextRelease(ctx: Ref);
}
struct Owned(Ref, unsafe extern "C" fn(Ref));
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: each Owned pairs a Create result with the matching Release function.
            unsafe { (self.1)(self.0) }
        }
    }
}
pub struct Page {
    pub count: usize,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}
pub fn render(data: &[u8], index: usize) -> Result<Page> {
    // SAFETY: data lives until both document and provider drop. The page is borrowed
    // from the live document, the context is released before moving its backing
    // RGBA buffer, and dimensions are bounded before the stride calculation.
    unsafe {
        let provider = Owned(
            CGDataProviderCreateWithData(std::ptr::null_mut(), data.as_ptr(), data.len(), None),
            CGDataProviderRelease,
        );
        ensure!(!provider.0.is_null(), "PDF data unavailable");
        let pdf = Owned(
            CGPDFDocumentCreateWithProvider(provider.0),
            CGPDFDocumentRelease,
        );
        ensure!(!pdf.0.is_null(), "Invalid PDF");
        let count = CGPDFDocumentGetNumberOfPages(pdf.0);
        ensure!(
            (1..=20000).contains(&count),
            "PDF page count is out of range"
        );
        let page = CGPDFDocumentGetPage(pdf.0, index.min(count - 1) + 1);
        ensure!(!page.is_null(), "Could not open page");
        let Rect { mut w, mut h, .. } = CGPDFPageGetBoxRect(page, 1);
        if CGPDFPageGetRotationAngle(page) % 180 != 0 {
            std::mem::swap(&mut w, &mut h)
        }
        ensure!(
            w.is_finite() && h.is_finite() && w > 0. && h > 0.,
            "Invalid page dimensions"
        );
        let scale = (1600. / w).min(2200. / h);
        let width = ((w * scale).round() as usize).clamp(1, 1600);
        let height = ((h * scale).round() as usize).clamp(1, 2200);
        let mut pixels = vec![255; width * height * 4];
        let color = Owned(CGColorSpaceCreateDeviceRGB(), CGColorSpaceRelease);
        ensure!(!color.0.is_null(), "PDF color space unavailable");
        let ctx = Owned(
            CGBitmapContextCreate(pixels.as_mut_ptr(), width, height, 8, width * 4, color.0, 1),
            CGContextRelease,
        );
        ensure!(!ctx.0.is_null(), "PDF rendering unavailable");
        let rect = Rect {
            x: 0.,
            y: 0.,
            w: width as f64,
            h: height as f64,
        };
        CGContextConcatCTM(ctx.0, CGPDFPageGetDrawingTransform(page, 1, rect, 0, true));
        CGContextDrawPDFPage(ctx.0, page);
        drop(ctx);
        Ok(Page {
            count,
            width: width as u32,
            height: height as u32,
            pixels,
        })
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn renders_selected_pdf_page() {
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (index,object) in [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << >> /Contents 5 0 R >>",
            "<< /Length 17 >>\nstream\n0 0 200 100 re f\nendstream"
        ].iter().enumerate(){
            offsets.push(pdf.len());pdf.push_str(&format!("{} 0 obj\n{}\nendobj\n",index+1,object));
        }
        let xref = pdf.len();
        pdf.push_str("xref\n0 6\n0000000000 65535 f \n");
        for pos in offsets {
            pdf.push_str(&format!("{pos:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
        ));
        let page = super::render(pdf.as_bytes(), 1).unwrap();
        assert_eq!((page.count, page.width, page.height), (2, 1600, 800));
        assert!(page.pixels.contains(&0));
    }
}
