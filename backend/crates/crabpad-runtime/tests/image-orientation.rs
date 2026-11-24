use crabpad_runtime::render::image::{self, Asset, Caps, Format, ImageContext, ImageLoader, CAPS};
use crabpad_runtime::vline::{Tree, VLayout, parse_ops, paint::{paint, PaintOp}, sheet::ThemeKind};
use crabpad_runtime::render::{Renderer, Scene, ImageSpec, SceneDraw};
use cosmic_text::{FontSystem, SwashCache};

// tools/gen-jpeg-fixture.ps1: 24x16 JPEG, six 8x8 color cells, quality 100.
const JPEG: &str = include_str!("fixtures/jpeg-orientation.base64");

fn u16_at(bytes: &mut [u8], offset: usize, value: u16, little: bool) {
    bytes[offset..offset + 2].copy_from_slice(&if little { value.to_le_bytes() } else { value.to_be_bytes() });
}
fn u32_at(bytes: &mut [u8], offset: usize, value: u32, little: bool) {
    bytes[offset..offset + 4].copy_from_slice(&if little { value.to_le_bytes() } else { value.to_be_bytes() });
}
fn tiff(orientation: u16, little: bool) -> Vec<u8> {
    let mut bytes = vec![0; 26];
    bytes[..2].copy_from_slice(if little { b"II" } else { b"MM" });
    u16_at(&mut bytes, 2, 42, little);
    u32_at(&mut bytes, 4, 8, little);
    u16_at(&mut bytes, 8, 1, little);
    u16_at(&mut bytes, 10, 0x0112, little);
    u16_at(&mut bytes, 12, 3, little);
    u32_at(&mut bytes, 14, 1, little);
    u16_at(&mut bytes, 18, orientation, little);
    bytes
}
fn jpeg(exif: Option<&[u8]>) -> Vec<u8> {
    let mut bytes = image::b64_decode(JPEG).unwrap();
    if let Some(tiff) = exif {
        let mut segment = vec![0xff, 0xe1];
        segment.extend_from_slice(&u16::try_from(tiff.len() + 8).unwrap().to_be_bytes());
        segment.extend_from_slice(b"Exif\0\0");
        segment.extend_from_slice(tiff);
        bytes.splice(2..2, segment);
    }
    bytes
}
fn pixels(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let Asset::Raster { w, h, rgba } = image::decode(bytes, Format::Jpeg, CAPS).unwrap() else { panic!("expected JPEG raster") };
    (w, h, rgba.to_vec())
}
fn expected(source: &(u32, u32, Vec<u8>), orientation: u16) -> (u32, u32, Vec<u8>) {
    let mut rows = source.2.chunks_exact(source.0 as usize * 4)
        .map(|row| row.chunks_exact(4).map(|pixel| <[u8; 4]>::try_from(pixel).unwrap()).collect::<Vec<_>>()).collect::<Vec<_>>();
    if orientation >= 5 {
        rows = (0..source.0 as usize).map(|column| rows.iter().map(|row| row[column]).collect()).collect();
    }
    if [2, 3, 6, 7].contains(&orientation) { for row in &mut rows { row.reverse(); } }
    if [3, 4, 7, 8].contains(&orientation) { rows.reverse(); }
    (rows[0].len() as u32, rows.len() as u32, rows.into_iter().flatten().flatten().collect())
}

#[test]
fn jpeg_exif_eight_orientations_match_exact_decoded_pixels_in_both_byte_orders() {
    let baseline = pixels(&jpeg(None));
    assert_eq!((baseline.0, baseline.1), (24, 16));
    let mut failures = Vec::new();
    for little in [true, false] {
        for orientation in 1..=8 {
            let actual = pixels(&jpeg(Some(&tiff(orientation, little))));
            let wanted = expected(&baseline, orientation);
            if actual != wanted {
                failures.push(format!("little={little} orientation={orientation} dims={}x{} expected={}x{} pixel_difference={}",
                    actual.0, actual.1, wanted.0, wanted.1, actual.2.iter().zip(&wanted.2).filter(|(a, b)| a != b).count()));
            }
        }
    }
    assert!(failures.is_empty(), "JPEG orientation mismatch: {failures:#?}");
}

#[test]
fn jpeg_missing_orientation_defaults_to_identity_without_following_thumbnail_ifd() {
    let baseline = pixels(&jpeg(None));
    for little in [true, false] {
        let mut no_orientation = tiff(8, little);
        u16_at(&mut no_orientation, 10, 0x0100, little);
        u32_at(&mut no_orientation, 22, 26, little);
        no_orientation.extend_from_slice(&tiff(6, little)[8..]);
        assert_eq!(pixels(&jpeg(Some(&no_orientation))), baseline, "thumbnail orientation cannot rotate the main image");
        let mut empty = tiff(1, little);
        u16_at(&mut empty, 8, 0, little);
        empty[10..14].fill(0);
        empty.truncate(14);
        assert_eq!(pixels(&jpeg(Some(&empty))), baseline);
    }
}

#[test]
fn jpeg_malformed_orientation_is_a_readable_failure_not_an_out_of_bounds_read() {
    let mut accepted = Vec::new();
    for little in [true, false] {
        let valid = tiff(6, little);
        let mut cases = Vec::new();
        for length in [1, 7, 9, 18, 25] { cases.push((format!("truncated-{length}"), valid[..length].to_vec())); }
        let mut bytes = valid.clone(); bytes[..2].copy_from_slice(b"xx"); cases.push(("byte-order".into(), bytes));
        let mut bytes = valid.clone(); u16_at(&mut bytes, 2, 43, little); cases.push(("magic".into(), bytes));
        let mut bytes = valid.clone(); u32_at(&mut bytes, 4, u32::MAX, little); cases.push(("ifd-offset".into(), bytes));
        let mut bytes = valid.clone(); u32_at(&mut bytes, 4, 2, little); cases.push(("ifd-in-header".into(), bytes));
        let mut bytes = valid.clone(); u16_at(&mut bytes, 8, u16::MAX, little); cases.push(("entry-count".into(), bytes));
        let mut bytes = valid.clone(); u16_at(&mut bytes, 12, 4, little); cases.push(("orientation-type".into(), bytes));
        let mut bytes = valid.clone(); u32_at(&mut bytes, 14, u32::MAX, little); cases.push(("orientation-count".into(), bytes));
        for value in [0, 9, u16::MAX] {
            let mut bytes = valid.clone(); u16_at(&mut bytes, 18, value, little); cases.push((format!("orientation-value-{value}"), bytes));
        }
        let mut bytes = valid.clone();
        bytes.splice(22..22, valid[10..22].iter().copied());
        u16_at(&mut bytes, 8, 2, little);
        cases.push(("duplicate-orientation".into(), bytes));
        for (label, data) in cases {
            match image::decode(&jpeg(Some(&data)), Format::Jpeg, CAPS) {
                Ok(_) => accepted.push(format!("little={little} {label}")),
                Err(error) => assert!(error.contains("JPEG") && error.contains("EXIF"), "little={little} {label}: {error}"),
            }
        }
    }
    assert!(accepted.is_empty(), "malformed JPEG EXIF silently accepted: {accepted:#?}");
}

#[test]
fn oriented_jpeg_worker_preserves_swapped_natural_dimensions_after_atlas_downsampling() {
    let bytes = jpeg(Some(&tiff(6, true)));
    let directory = std::env::temp_dir().join(format!("jpeg-orientation-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&directory).unwrap();
    let file = directory.join("portrait.jpg");
    std::fs::write(&file, &bytes).unwrap();
    let source = file.to_string_lossy().into_owned();
    let context = ImageContext::default();
    context.note(&source);
    let requests = context.take_requests();
    let (send, receive) = std::sync::mpsc::channel();
    let worker = ImageLoader::spawn_scoped(context.clone(), move || { send.send(()).unwrap(); });
    worker.submit_requests(&requests);
    receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(context.intrinsic(&source), Some((16, 24)), "worker completion must report the oriented dimensions");
    let fitted = image::fit_asset((*context.asset(&source).unwrap()).clone(), 12);
    assert_eq!(fitted.dims(), (8, 12));
    assert_eq!(fitted.natural_size(), (16, 24));
    drop(worker);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[test]
fn jpeg_orientation_accepts_offset_ifd_and_ignores_unrelated_external_values() {
    let baseline = pixels(&jpeg(None));
    for little in [true, false] {
        let mut bytes = tiff(7, little);
        bytes.splice(8..8, [0; 8]);
        u32_at(&mut bytes, 4, 16, little);
        let mut unrelated = vec![0; 12];
        u16_at(&mut unrelated, 0, 0x010e, little);
        u16_at(&mut unrelated, 2, 2, little);
        u32_at(&mut unrelated, 4, u32::MAX, little);
        u32_at(&mut unrelated, 8, u32::MAX, little);
        bytes.splice(18..18, unrelated);
        u16_at(&mut bytes, 16, 2, little);
        assert_eq!(pixels(&jpeg(Some(&bytes))), expected(&baseline, 7));
        let mut no_ifd = tiff(8, little);
        u32_at(&mut no_ifd, 4, 0, little);
        no_ifd.truncate(8);
        assert_eq!(pixels(&jpeg(Some(&no_ifd))), baseline);
    }
}

#[test]
fn oriented_jpeg_pixels_and_intrinsic_layout_reach_gpu_at_three_dpi_values() {
    let baseline = pixels(&jpeg(None));
    let centers = [[4, 4], [12, 4], [20, 4], [4, 12], [12, 12], [20, 12]];
    let cells = [(3, 2, vec![0, 1, 2, 3, 4, 5]), (3, 2, vec![2, 1, 0, 5, 4, 3]),
        (3, 2, vec![5, 4, 3, 2, 1, 0]), (3, 2, vec![3, 4, 5, 0, 1, 2]),
        (2, 3, vec![0, 3, 1, 4, 2, 5]), (2, 3, vec![3, 0, 4, 1, 5, 2]),
        (2, 3, vec![5, 2, 4, 1, 3, 0]), (2, 3, vec![2, 5, 1, 4, 0, 3])];
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT"));
        for orientation in 1..=8 {
            let src = format!("fixture-{orientation}");
            tree.images.note(&src);
            let request = tree.images.take_requests().pop().unwrap();
            tree.images.complete(&request, image::decode(&jpeg(Some(&tiff(orientation, true))), Format::Jpeg, CAPS));
            let id = u32::from(orientation) + 1;
            let left = 10 + (u32::from(orientation) - 1) * 34;
            tree.replay(&parse_ops(&format!("c\x1f{id}\x1fimg\x1ei\x1f{id}\x1f1\x1f-\x1ep\x1f{id}\x1fsrc\x1f{src}\x1ey\x1f{id}\x1fposition\x1fabsolute\x1ey\x1f{id}\x1fleft\x1f{left}px\x1ey\x1f{id}\x1ftop\x1f10px")));
        }
        tree.resolve_native_styles_scaled(ThemeKind::Light, 300.0, 60.0, dpi);
        let layout = VLayout::build(&tree, 300.0 * dpi, 60.0 * dpi).unwrap();
        let mut font = FontSystem::new();
        let painted = paint(&tree, &layout, &mut font);
        let mut renderer = Renderer::new_offscreen((300.0 * dpi) as u32, (60.0 * dpi) as u32);
        renderer.set_clear([0.0; 4]);
        let mut scene = Scene::new(&mut font);
        scene.set_background(&painted.quads);
        scene.set_shadows(&painted.shadows);
        scene.set_lines(&renderer.queue, &mut font, &mut SwashCache::new(), &mut renderer.atlas, &[]);
        let assets = painted.images.iter().map(|image| tree.images.asset(&image.src)).collect::<Vec<_>>();
        let keys = painted.images.iter().map(|image| tree.images.cache_key(&image.src)).collect::<Vec<_>>();
        let images = painted.images.iter().zip(&assets).zip(&keys).map(|((image, asset), key)| ImageSpec {
            key, rect: image.rect, alpha: image.alpha, asset: asset.as_deref(),
        }).collect::<Vec<_>>();
        scene.set_images(&renderer.queue, &mut renderer.images, &images);
        renderer.upload(&mut scene);
        renderer.set_draw_order(painted.order.iter().map(|op| match *op {
            PaintOp::Image(i) => SceneDraw::Image(i), PaintOp::Clip(clip) => SceneDraw::Clip(clip),
            _ => panic!("unexpected image-only draw op: {op:?}"),
        }).collect());
        renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
        let (width, _, pixels) = renderer.read_offscreen();
        for (index, (columns, rows, order)) in cells.iter().enumerate() {
            let id = index as u32 + 2;
            let rect = layout.rects[&id];
            assert_eq!([rect.w, rect.h], [*columns as f32 * 8.0 * dpi, *rows as f32 * 8.0 * dpi], "orientation={} dpi={dpi}", index + 1);
            for (cell, source) in order.iter().enumerate() {
                let x = (rect.x + ((cell % columns) * 8 + 4) as f32 * dpi) as u32;
                let y = (rect.y + ((cell / columns) * 8 + 4) as f32 * dpi) as u32;
                let at = ((y * width + x) * 4) as usize;
                let source_at = ((centers[*source][1] * 24 + centers[*source][0]) * 4) as usize;
                let actual = &pixels[at..at + 4];
                let wanted = &baseline.2[source_at..source_at + 4];
                assert!(actual.iter().zip(wanted).all(|(a, b)| a.abs_diff(*b) <= 3), "orientation={} dpi={dpi} cell={cell} point={x},{y} actual={actual:?} wanted={wanted:?}", index + 1);
            }
        }
    }
}

#[test]
fn jpeg_orientation_cannot_bypass_the_existing_dimension_caps() {
    let bytes = jpeg(Some(&tiff(8, false)));
    assert!(image::decode(&bytes, Format::Jpeg, Caps { max_edge: 24, max_pixels: 383 }).is_err());
    assert!(image::decode(&bytes, Format::Jpeg, Caps { max_edge: 23, max_pixels: 384 }).is_err());
    assert!(image::decode(&bytes, Format::Jpeg, Caps { max_edge: 24, max_pixels: 384 }).is_ok());
}
