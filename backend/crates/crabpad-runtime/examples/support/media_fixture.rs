use cosmic_text::{FontSystem, SwashCache};
use crabpad_runtime::{
    render::{Renderer, Scene, SceneDraw},
    vline::{
        Tree, VLayout,
        paint::{PaintOp, paint, to_line_spec},
    },
};
use std::path::{Component, Path, PathBuf};

pub(crate) fn plain(path: &Path) -> Result<(), String> {
    let mut current = PathBuf::new();
    for part in path.components() {
        if matches!(part, Component::ParentDir) {
            return Err("parent traversal is forbidden".into());
        }
        current.push(part.as_os_str());
        if matches!(part, Component::Prefix(_)) {
            continue;
        }
        let metadata = std::fs::symlink_metadata(&current)
            .map_err(|error| format!("plain path {}: {error}", current.display()))?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("linked path is forbidden".into());
            }
        }
        if metadata.file_type().is_symlink() {
            return Err("linked path is forbidden".into());
        }
    }
    Ok(())
}

pub(crate) fn input(root: &Path, name: &str) -> Result<String, String> {
    if !matches!(name, "media.cjs" | "navigation.cjs" | "author.tbl") {
        return Err("unexpected fixture input".into());
    }
    let file = root.join(name);
    plain(&file)?;
    String::from_utf8(crabpad_runtime::render::image::read_bounded(
        &file,
        4 * 1024 * 1024,
    )?)
    .map_err(|error| error.to_string())
}

pub(crate) fn probe(frame: &(Tree, VLayout), name: &str) -> u32 {
    frame
        .0
        .nodes
        .iter()
        .enumerate()
        .find_map(|(id, node)| {
            node.as_ref()
                .filter(|node| node.prop("data-probe") == Some(name))
                .map(|_| id as u32)
        })
        .expect("media probe")
}

pub(crate) fn draw(
    renderer: &mut Renderer,
    font: &mut FontSystem,
    frame: &(Tree, VLayout),
) -> Vec<u8> {
    let painted = paint(&frame.0, &frame.1, font);
    let mut scene = Scene::new(font);
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    let lines = painted.texts.iter().map(to_line_spec).collect::<Vec<_>>();
    scene.set_lines(
        &renderer.queue,
        font,
        &mut SwashCache::new(),
        &mut renderer.atlas,
        &lines,
    );
    renderer.set_draw_order(
        painted
            .order
            .iter()
            .map(|op| match *op {
                PaintOp::Quad(i) => SceneDraw::Quad(i),
                PaintOp::Text(i) => SceneDraw::Text(i),
                PaintOp::Image(i) => SceneDraw::Image(i),
                PaintOp::Shadow(i) => SceneDraw::Shadow(i),
                PaintOp::Clip(c) => SceneDraw::Clip(c),
                PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a),
                PaintOp::PopOpacity => SceneDraw::PopOpacity,
                PaintOp::PushTransform(m) => SceneDraw::PushTransform(m),
                PaintOp::PopTransform => SceneDraw::PopTransform,
                PaintOp::PushRoundedClip(c) => SceneDraw::PushRoundedClip(c),
                PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
            })
            .collect(),
    );
    renderer.upload(&mut scene);
    renderer.ensure_offscreen();
    renderer.draw(renderer.offscreen_view());
    renderer.poll_wait();
    renderer.read_offscreen().2
}

pub(crate) fn save(root: &Path, case: usize, phase: usize, width: u32, height: u32, pixels: &[u8]) {
    plain(root).unwrap();
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(format!("media-{case}-{phase}.png")))
        .unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(pixels)
        .unwrap();
}
