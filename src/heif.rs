//! 内置 HEIC/HEIF 解码（libheif + libde265 静态编入二进制）。
//! 不启动外部进程、不依赖系统 libheif / heif-convert。

use std::ffi::{c_char, c_int, c_void, CStr};

#[repr(C)]
struct HeifContext {
    _private: [u8; 0],
}
#[repr(C)]
struct HeifImageHandle {
    _private: [u8; 0],
}
#[repr(C)]
struct HeifImage {
    _private: [u8; 0],
}
#[repr(C)]
struct HeifError {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}

extern "C" {
    fn heif_context_alloc() -> *mut HeifContext;
    fn heif_context_free(ctx: *mut HeifContext);
    fn heif_context_read_from_memory_without_copy(
        ctx: *mut HeifContext,
        mem: *const c_void,
        size: usize,
        options: *const c_void,
    ) -> HeifError;
    fn heif_context_get_primary_image_handle(
        ctx: *mut HeifContext,
        out: *mut *mut HeifImageHandle,
    ) -> HeifError;
    fn heif_image_handle_release(handle: *const HeifImageHandle);
    fn heif_decode_image(
        handle: *const HeifImageHandle,
        out: *mut *mut HeifImage,
        colorspace: c_int,
        chroma: c_int,
        options: *const c_void,
    ) -> HeifError;
    fn heif_image_get_width(img: *const HeifImage, channel: c_int) -> c_int;
    fn heif_image_get_height(img: *const HeifImage, channel: c_int) -> c_int;
    fn heif_image_get_plane_readonly(
        img: *const HeifImage,
        channel: c_int,
        out_stride: *mut c_int,
    ) -> *const u8;
    fn heif_image_release(img: *const HeifImage);
}

fn err_msg(e: HeifError) -> String {
    let msg = if e.message.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(e.message) }
            .to_string_lossy()
            .into_owned()
    };
    format!("code={} subcode={} {}", e.code, e.subcode, msg)
}

const HEIF_COLORSPACE_RGB: c_int = 1;
const HEIF_CHROMA_INTERLEAVED_RGBA: c_int = 11;
const HEIF_CHANNEL_INTERLEAVED: c_int = 10;

/// 解码 HEIF/HEIC 字节为 RGBA8（行优先、宽高见返回值）。
pub fn decode_rgba(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    unsafe {
        let ctx = heif_context_alloc();
        if ctx.is_null() {
            return Err("libheif: context_alloc 失败".into());
        }
        let result = (|| -> Result<(Vec<u8>, u32, u32), String> {
            let e = heif_context_read_from_memory_without_copy(
                ctx,
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                std::ptr::null(),
            );
            if e.code != 0 {
                return Err(format!("libheif 读取失败: {}", err_msg(e)));
            }
            let mut handle: *mut HeifImageHandle = std::ptr::null_mut();
            let e = heif_context_get_primary_image_handle(ctx, &mut handle);
            if e.code != 0 || handle.is_null() {
                return Err(format!("libheif 获取主图失败: {}", err_msg(e)));
            }
            let mut img: *mut HeifImage = std::ptr::null_mut();
            let e = heif_decode_image(
                handle,
                &mut img,
                HEIF_COLORSPACE_RGB,
                HEIF_CHROMA_INTERLEAVED_RGBA,
                std::ptr::null(),
            );
            heif_image_handle_release(handle);
            if e.code != 0 || img.is_null() {
                return Err(format!("libheif 解码失败: {}", err_msg(e)));
            }
            let w = heif_image_get_width(img, HEIF_CHANNEL_INTERLEAVED);
            let h = heif_image_get_height(img, HEIF_CHANNEL_INTERLEAVED);
            if w <= 0 || h <= 0 {
                heif_image_release(img);
                return Err("libheif 返回空尺寸".into());
            }
            let mut stride: c_int = 0;
            let plane = heif_image_get_plane_readonly(img, HEIF_CHANNEL_INTERLEAVED, &mut stride);
            if plane.is_null() || stride <= 0 {
                heif_image_release(img);
                return Err("libheif 返回空像素平面".into());
            }
            let (w_u, h_u) = (w as usize, h as usize);
            let row = w_u * 4;
            let mut out = vec![0u8; row * h_u];
            for y in 0..h_u {
                let src = std::slice::from_raw_parts(plane.add(y * stride as usize), row);
                out[y * row..(y + 1) * row].copy_from_slice(src);
            }
            heif_image_release(img);
            Ok((out, w as u32, h as u32))
        })();
        heif_context_free(ctx);
        result
    }
}
