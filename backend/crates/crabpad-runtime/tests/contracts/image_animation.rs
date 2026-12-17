use crabpad_runtime::render::image::{self, Asset, Format, CAPS};
use std::io::Cursor;
use std::time::{Duration, Instant};

fn context() -> image::ImageContext {
    let context = image::ImageContext::default();
    context.note("animation");
    let request = context.take_requests().pop().unwrap();
    context.complete(&request, image::decode(&gif_frames(3, 2, 2), Format::Gif, CAPS));
    context
}
fn presented(context: &image::ImageContext, time: Option<Instant>) -> (String, [u8; 4]) {
    let frames = context.present_at(&["animation"], time);
    let frame = frames.first().unwrap();
    let asset = frame.asset.as_deref().unwrap();
    let rgba = match asset { Asset::Raster { rgba, .. } | Asset::ScaledRaster { rgba, .. } => rgba, _ => panic!("presentation must expose one raster frame") };
    (frame.key.clone(), rgba[..4].try_into().unwrap())
}

#[test]
fn animation_clock_selects_frames_and_stops_at_the_last_finite_play() {
    let context = context();
    let start = Instant::now();
    let mut keys = Vec::new();
    for (ms, color, next) in [(0, [255, 0, 0, 255], Some(30)), (29, [255, 0, 0, 255], Some(30)),
        (30, [0, 255, 0, 255], Some(70)), (70, [0, 0, 255, 255], Some(120)),
        (120, [255, 0, 0, 255], Some(150)), (359, [0, 0, 255, 255], Some(360)),
        (360, [0, 0, 255, 255], None), (60000, [0, 0, 255, 255], None)] {
        let (key, actual) = presented(&context, Some(start + Duration::from_millis(ms)));
        keys.push(key);
        assert_eq!(actual, color, "animation elapsed={ms}ms");
        assert_eq!(context.animation_deadline(), next.map(|ms| start + Duration::from_millis(ms)), "deadline elapsed={ms}ms");
    }
    assert_eq!(keys[0], keys[1]);
    assert_ne!(keys[1], keys[2]);
    assert_eq!(keys[0], keys[4], "loop frame must reuse its stable atlas key");
}

#[test]
fn animation_freezes_offscreen_and_pauses_without_visible_sources() {
    let context = context();
    let start = Instant::now();
    assert_eq!(presented(&context, None).1, [255, 0, 0, 255]);
    assert_eq!(context.animation_deadline(), None, "offscreen sampling must not arm a clock");
    presented(&context, Some(start));
    context.present_at(&[], Some(start + Duration::from_millis(20)));
    assert_eq!(context.animation_deadline(), None);
    let resumed = start + Duration::from_secs(10);
    assert_eq!(presented(&context, Some(resumed)).1, [255, 0, 0, 255]);
    assert_eq!(context.animation_deadline(), Some(resumed + Duration::from_millis(10)), "hidden time must not accumulate callbacks or consume the remaining play");
    assert_eq!(presented(&context, Some(resumed + Duration::from_millis(10))).1, [0, 255, 0, 255]);
    let key = presented(&context, Some(resumed + Duration::from_millis(11))).0;
    assert_eq!(presented(&context, None).1, [255, 0, 0, 255]);
    assert_eq!(context.animation_deadline(), Some(resumed + Duration::from_millis(50)), "offscreen read does not mutate a live clock");
    context.invalidate();
    assert_eq!(context.animation_deadline(), None);
    context.note("animation");
    let request = context.take_requests().pop().unwrap();
    context.complete(&request, image::decode(&gif_frames(3, 2, 2), Format::Gif, CAPS));
    let reloaded = presented(&context, Some(resumed + Duration::from_secs(1)));
    assert_eq!(reloaded.1, [255, 0, 0, 255]);
    assert_ne!(reloaded.0, key);
}

#[test]
fn animation_deadlines_ignore_static_missing_and_finished_images_and_keep_indices() {
    let context = context();
    context.note("static");
    let request = context.take_requests().pop().unwrap();
    context.complete(&request, image::decode(&gif_frames(1, 2, 2), Format::Gif, CAPS));
    let start = Instant::now();
    let first = context.present_at(&["missing", "animation", "static", "animation"], Some(start));
    assert_eq!(first.len(), 4);
    assert!(first[0].asset.is_none());
    assert_eq!(first[1].key, first[3].key);
    assert_eq!(context.animation_deadline(), Some(start + Duration::from_millis(30)));
    context.present_at(&["static", "missing"], Some(start + Duration::from_millis(5)));
    assert_eq!(context.animation_deadline(), None);
}

#[test]
fn animation_atlas_identity_cannot_collide_with_a_static_source_name() {
    let context = context();
    context.note("animation:frame:0");
    let request = context.take_requests().pop().unwrap();
    context.complete(&request, image::decode(&gif_frames(1, 2, 2), Format::Gif, CAPS));
    let frames = context.present_at(&["animation", "animation:frame:0"], None);
    assert_ne!(frames[0].key, frames[1].key, "source text cannot alias a generated frame suffix");
}

#[test]
fn animation_frame_selection_handles_fractional_time_and_large_skips_without_replay() {
    let context = image::ImageContext::default();
    context.note("animation");
    let request = context.take_requests().pop().unwrap();
    let mut asset = image::decode(&gif_frames(3, 2, 2), Format::Gif, CAPS).unwrap();
    if let Asset::Animated { plays, .. } = &mut asset { *plays = None; }
    context.complete(&request, Ok(asset));
    let start = Instant::now();
    presented(&context, Some(start));
    presented(&context, Some(start + Duration::from_micros(29999)));
    assert_eq!(context.animation_deadline(), Some(start + Duration::from_millis(30)));
    let late = start + Duration::from_millis(120_000_030);
    assert_eq!(presented(&context, Some(late)).1, [0, 255, 0, 255]);
    assert_eq!(context.animation_deadline(), Some(late + Duration::from_millis(40)));
}

fn gif_frames(count: usize, width: u16, height: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, width, height, &[255, 0, 0, 0, 255, 0, 0, 0, 255]).unwrap();
        encoder.set_repeat(gif::Repeat::Finite(2)).unwrap();
        for index in 0..count {
            let mut frame = gif::Frame::default();
            frame.width = width;
            frame.height = height;
            frame.delay = 3 + index as u16 % 4;
            frame.dispose = gif::DisposalMethod::Keep;
            frame.buffer = std::borrow::Cow::Owned(vec![(index % 3) as u8; usize::from(width) * usize::from(height)]);
            encoder.write_frame(&frame).unwrap();
        }
    }
    bytes
}

fn chunk(bytes: &mut Vec<u8>, fourcc: &[u8; 4], payload: &[u8]) {
    bytes.extend_from_slice(fourcc);
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    if payload.len() % 2 == 1 { bytes.push(0); }
}
fn u24(value: u32) -> [u8; 3] { [value as u8, (value >> 8) as u8, (value >> 16) as u8] }
fn webp_frames(count: usize, width: u32, height: u32) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    let mut header = vec![0x02, 0, 0, 0];
    header.extend_from_slice(&u24(width - 1));
    header.extend_from_slice(&u24(height - 1));
    chunk(&mut body, b"VP8X", &header);
    chunk(&mut body, b"ANIM", &[0, 0, 0, 0, 2, 0]);
    for index in 0..count {
        let color = [[255, 0, 0], [0, 255, 0], [0, 0, 255]][index % 3];
        let mut encoded = Vec::new();
        image_webp::WebPEncoder::new(&mut encoded).encode(&color.repeat((width * height) as usize), width, height, image_webp::ColorType::Rgb8).unwrap();
        assert_eq!(&encoded[12..16], b"VP8L");
        let mut frame = vec![0; 6];
        frame.extend_from_slice(&u24(width - 1));
        frame.extend_from_slice(&u24(height - 1));
        frame.extend_from_slice(&u24(30 + index as u32 % 4 * 10));
        frame.push(2);
        frame.extend_from_slice(&encoded[12..]);
        chunk(&mut body, b"ANMF", &frame);
    }
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&body);
    let decoder = image_webp::WebPDecoder::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(decoder.num_frames(), count as u32, "fixture must contain real WebP frames");
    bytes
}

#[test]
fn animated_decoders_retain_all_frame_pixels_instead_of_only_first_frame() {
    for (format, bytes, expected_plays) in [(Format::Gif, gif_frames(3, 8, 8), Some(3)), (Format::WebP, webp_frames(3, 8, 8), Some(2))] {
        let asset = image::decode(&bytes, format, CAPS).unwrap();
        assert_eq!(asset.natural_size(), (8, 8));
        assert!(asset.bytes() >= 3 * 8 * 8 * 4);
        let Asset::Animated { frames, plays, .. } = asset else { panic!("{format:?}: missing animation") };
        assert_eq!(plays, expected_plays, "GIF repeat count and WebP play count are distinct");
        assert_eq!(frames.len(), 3);
        for (index, frame) in frames.iter().enumerate() {
            assert_eq!(frame.duration_ms, 30 + index as u32 * 10);
            let color = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]][index];
            assert!(frame.rgba.chunks_exact(4).all(|pixel| pixel == color), "{format:?} frame={index} pixels must not duplicate the first frame");
        }
    }
}

#[test]
fn gif_subrect_disposal_and_transparency_are_composited_before_caching() {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, 3, 1, &[0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]).unwrap();
        encoder.set_repeat(gif::Repeat::Infinite).unwrap();
        for (left, data, dispose, transparent) in [
            (0, vec![1, 1, 1], gif::DisposalMethod::Keep, None),
            (1, vec![2], gif::DisposalMethod::Previous, None),
            (2, vec![3], gif::DisposalMethod::Background, None),
            (0, vec![0], gif::DisposalMethod::Keep, Some(0)),
        ] {
            let mut frame = gif::Frame::default();
            frame.width = data.len() as u16; frame.height = 1; frame.left = left;
            frame.delay = 0; frame.dispose = dispose; frame.transparent = transparent;
            frame.buffer = std::borrow::Cow::Owned(data);
            encoder.write_frame(&frame).unwrap();
        }
    }
    let Asset::Animated { frames, plays, .. } = image::decode(&bytes, Format::Gif, CAPS).unwrap() else { panic!("animation missing") };
    assert_eq!(plays, None);
    let red = [255, 0, 0, 255]; let green = [0, 255, 0, 255]; let blue = [0, 0, 255, 255];
    for (frame, expected) in frames.iter().zip([[red, red, red], [red, green, red], [red, red, blue], [red, red, [0; 4]]]) {
        assert_eq!(frame.duration_ms, 20, "zero delay is clamped, not a busy loop");
        assert_eq!(&*frame.rgba, expected.as_flattened());
    }
}

#[test]
fn webp_subrect_alpha_blending_and_disposal_preserve_the_canvas() {
    let mut body = b"WEBP".to_vec();
    let mut header = vec![0x12, 0, 0, 0];
    header.extend_from_slice(&u24(3)); header.extend_from_slice(&u24(1));
    chunk(&mut body, b"VP8X", &header);
    chunk(&mut body, b"ANIM", &[0, 0, 0, 0, 0, 0]);
    for (x, width, color, flags, duration) in [(0, 4, [255, 0, 0, 255], 2, 0),
        (0, 2, [0, 0, 255, 128], 1, 10), (2, 2, [0, 255, 0, 255], 2, 40)] {
        let mut encoded = Vec::new();
        image_webp::WebPEncoder::new(&mut encoded).encode(&color.repeat((width * 2) as usize), width, 2, image_webp::ColorType::Rgba8).unwrap();
        let mut frame = Vec::new();
        frame.extend_from_slice(&u24(x / 2)); frame.extend_from_slice(&u24(0));
        frame.extend_from_slice(&u24(width - 1)); frame.extend_from_slice(&u24(1));
        frame.extend_from_slice(&u24(duration)); frame.push(flags);
        frame.extend_from_slice(&encoded[12..]);
        chunk(&mut body, b"ANMF", &frame);
    }
    let mut bytes = b"RIFF".to_vec(); bytes.extend_from_slice(&(body.len() as u32).to_le_bytes()); bytes.extend(body);
    let Asset::Animated { frames, plays, .. } = image::decode(&bytes, Format::WebP, CAPS).unwrap() else { panic!("animation missing") };
    assert_eq!(plays, None);
    assert_eq!(frames.iter().map(|frame| frame.duration_ms).collect::<Vec<_>>(), [20, 20, 40]);
    assert_eq!(&frames[0].rgba[..4], &[255, 0, 0, 255]);
    let blended = &frames[1].rgba[..4];
    assert!(blended[0].abs_diff(127) <= 1 && blended[1] == 0 && blended[2].abs_diff(128) <= 1 && blended[3] == 255, "actual blended={blended:?}");
    assert_eq!(&frames[1].rgba[8..12], &[255, 0, 0, 255]);
    assert_eq!(&frames[2].rgba[..4], &[0; 4], "dispose previous subrect to transparent");
    assert_eq!(&frames[2].rgba[8..12], &[0, 255, 0, 255]);
}

#[test]
fn static_gif_does_not_inherit_the_multiframe_storage_limit() {
    let bytes = gif_frames(1, 3000, 3000);
    let result = image::decode(&bytes, Format::Gif, CAPS);
    assert!(result.is_ok(), "one 36 MB static raster remains below the existing 48 MB decode cap: {:?}", result.as_ref().err());
}

#[test]
fn animated_downsampling_preserves_every_frame_and_original_natural_size() {
    for (format, bytes) in [(Format::Gif, gif_frames(3, 8, 4)), (Format::WebP, webp_frames(3, 8, 4))] {
        let asset = image::fit_asset(image::decode(&bytes, format, CAPS).unwrap(), 4);
        assert_eq!(asset.dims(), (4, 2));
        assert_eq!(asset.natural_size(), (8, 4));
        let Asset::Animated { frames, .. } = asset else { panic!("fitting discarded animation") };
        assert_eq!(frames.len(), 3);
        for (index, frame) in frames.iter().enumerate() {
            let color = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]][index];
            assert_eq!(frame.rgba.len(), 4 * 2 * 4);
            assert!(frame.rgba.chunks_exact(4).all(|pixel| pixel == color));
        }
    }
}

#[test]
fn malformed_later_frames_are_not_silently_replaced_with_a_static_first_frame() {
    let mut gif = gif_frames(3, 2, 2);
    let images = gif.iter().enumerate().filter_map(|(index, byte)| (*byte == 0x2c).then_some(index)).collect::<Vec<_>>();
    assert_eq!(images.len(), 3, "known encoded fixture frame markers");
    gif[images[2] + 5..images[2] + 7].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(image::decode(&gif, Format::Gif, CAPS).is_err());
    let mut webp = webp_frames(3, 2, 2);
    let at = webp.windows(4).rposition(|window| window == b"VP8L").unwrap();
    webp[at + 8] = 0;
    assert!(image::decode(&webp, Format::WebP, CAPS).is_err());
}

#[test]
fn animation_frame_limit_accepts_the_boundary_and_static_files_remain_rasters() {
    for (format, bytes) in [(Format::Gif, gif_frames(256, 2, 2)), (Format::WebP, webp_frames(256, 2, 2))] {
        let Asset::Animated { frames, .. } = image::decode(&bytes, format, CAPS).unwrap() else { panic!("animation missing") };
        assert_eq!(frames.len(), 256);
    }
    assert!(matches!(image::decode(&gif_frames(1, 2, 2), Format::Gif, CAPS), Ok(Asset::Raster { .. })));
    assert!(matches!(image::decode(&webp_frames(1, 2, 2), Format::WebP, CAPS), Ok(Asset::Raster { .. })));
}

#[test]
fn animated_decoders_reject_frame_count_over_the_documented_limit() {
    let mut accepted = Vec::new();
    for (format, bytes) in [(Format::Gif, gif_frames(257, 2, 2)), (Format::WebP, webp_frames(257, 2, 2))] {
        match image::decode(&bytes, format, CAPS) {
            Ok(_) => accepted.push(format),
            Err(error) => assert!(error.contains("256") && error.contains("frame"), "format={format:?}: {error}"),
        }
    }
    assert!(accepted.is_empty(), "257 frames exceed the 256-frame limit: accepted={accepted:?}");
}

#[test]
fn animated_decoders_reject_total_frame_storage_over_the_documented_budget() {
    let mut accepted = Vec::new();
    for (format, bytes) in [(Format::Gif, gif_frames(129, 256, 256)), (Format::WebP, webp_frames(129, 256, 256))] {
        match image::decode(&bytes, format, CAPS) {
            Ok(_) => accepted.push(format),
            Err(error) => assert!(error.contains("animation") && error.contains("bytes"), "format={format:?}: {error}"),
        }
    }
    assert!(accepted.is_empty(), "129 RGBA frames of 256x256 exceed 32 MiB: accepted={accepted:?}");
}
