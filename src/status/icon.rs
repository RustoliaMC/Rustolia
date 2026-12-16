//! CraftServer loads server-icon.png once and sends a freshly encoded PNG.
use base64::{Engine, engine::general_purpose::STANDARD};

use crate::level::open_regular;
use crate::protocol::invalid;
use std::io::{self, Cursor, Read};
use std::path::Path;

const SIZE: u32 = 64;
const MAX_BYTES: usize = 1024 * 1024;

pub(super) fn load(root: &Path) -> Option<String> {
    match read(root) {
        Ok(uri) => Some(uri),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            eprintln!("Ignoring server-icon.png ({error})");
            None
        }
    }
}

fn read(root: &Path) -> io::Result<String> {
    let file = open_regular(&root.join("server-icon.png"), false)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(invalid("file exceeds 1 MiB"));
    }

    let mut decoder =
        png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: MAX_BYTES });
    decoder.ignore_checksums(false);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::EXPAND);
    if decoder.read_header_info()?.size() != (SIZE, SIZE) {
        return Err(invalid("expected a 64 by 64 PNG"));
    }
    let mut reader = decoder.read_info()?;
    // Even 16-bit RGBA needs only eight bytes per pixel.
    let mut pixels = vec![0; SIZE as usize * SIZE as usize * 8];
    let frame = reader.next_frame(&mut pixels)?;
    if (frame.width, frame.height) != (SIZE, SIZE) {
        return Err(invalid("expected a full 64 by 64 PNG frame"));
    }
    reader.finish()?;

    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, SIZE, SIZE);
    encoder.set_color(frame.color_type);
    encoder.set_depth(frame.bit_depth);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&pixels[..frame.buffer_size()])?;
    writer.finish()?;
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(&png)))
}
