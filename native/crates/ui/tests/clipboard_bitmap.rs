//! A screenshot on the Windows clipboard (a bare CF_DIB bitmap) pastes as a PNG image.
//! These tests replace what is on the real clipboard, so they run only on request:
//! `cargo test -p lizmeter-ui --test clipboard_bitmap -- --ignored --test-threads=1`.
#![cfg(windows)]

use gpui::{Application, ClipboardEntry, ImageFormat};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_DIB;

/// A BITMAPINFOHEADER for a bottom-up `width` x `height` image, followed by `rest`.
fn dib(width: i32, height: i32, bit_count: u16, compression: u32, rest: &[u8]) -> Vec<u8> {
  let mut d = Vec::new();
  d.extend_from_slice(&40u32.to_le_bytes());
  d.extend_from_slice(&width.to_le_bytes());
  d.extend_from_slice(&height.to_le_bytes());
  d.extend_from_slice(&1u16.to_le_bytes());
  d.extend_from_slice(&bit_count.to_le_bytes());
  d.extend_from_slice(&compression.to_le_bytes());
  d.extend_from_slice(&[0; 20]);
  d.extend_from_slice(rest);
  d
}

/// Puts `dib` on the clipboard as its only format, the way PrintScreen leaves a screenshot.
fn put_bitmap(dib: &[u8]) {
  unsafe {
    OpenClipboard(None).unwrap();
    EmptyClipboard().unwrap();
    let global = GlobalAlloc(GMEM_MOVEABLE, dib.len()).unwrap();
    std::ptr::copy_nonoverlapping(dib.as_ptr(), GlobalLock(global).cast::<u8>(), dib.len());
    let _ = GlobalUnlock(global);
    SetClipboardData(CF_DIB.0 as u32, Some(HANDLE(global.0))).unwrap();
    CloseClipboard().unwrap();
  }
}

/// Reads the clipboard through gpui and decodes the image it returns.
fn pasted_image() -> image::RgbaImage {
  let found = std::rc::Rc::new(std::cell::RefCell::new(None));
  let out = found.clone();
  Application::new().run(move |cx| {
    *out.borrow_mut() = cx.read_from_clipboard();
    cx.quit();
  });
  let item = found.borrow_mut().take().expect("the clipboard bitmap is read");
  let Some(ClipboardEntry::Image(img)) = item.entries().first() else { panic!("expected an image entry") };
  assert_eq!(img.format, ImageFormat::Png);
  image::load_from_memory_with_format(img.bytes(), image::ImageFormat::Png).unwrap().to_rgba8()
}

#[test]
#[ignore]
fn a_24_bit_screenshot_pastes_as_an_opaque_png() {
  // Two pixels, red then blue, stored as BGR and padded to 8 bytes.
  put_bitmap(&dib(2, 1, 24, 0, &[0, 0, 255, 255, 0, 0, 0, 0]));
  let img = pasted_image();
  assert_eq!(img.dimensions(), (2, 1));
  assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
  assert_eq!(img.get_pixel(1, 0).0, [0, 0, 255, 255]);
}

#[test]
#[ignore]
fn a_32_bit_bitmap_with_masks_after_the_header_keeps_its_colors() {
  let mut rest = Vec::new();
  for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF] {
    rest.extend_from_slice(&mask.to_le_bytes());
  }
  rest.extend_from_slice(&[0, 255, 0, 0]); // one green pixel, BGRX
  put_bitmap(&dib(1, 1, 32, 3, &rest));
  assert_eq!(pasted_image().get_pixel(0, 0).0, [0, 255, 0, 255]);
}
