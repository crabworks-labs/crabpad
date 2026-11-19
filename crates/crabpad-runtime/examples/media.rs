use std::{path::{Component,Path,PathBuf},time::Duration};
use cosmic_text::{FontSystem,SwashCache};
use crabpad_runtime::{render::{Renderer,Scene,SceneDraw},vline::{VlineApp,VLayout,Tree,StyleSet,host::{VlineHost,FrameClock},
    sheet::ThemeKind,paint::{paint,to_line_spec,PaintOp}}};
use serde_json::{json,Value};

pub(crate) fn plain(path:&Path) -> Result<(),String> {
    let mut current=PathBuf::new();
    for part in path.components() {
        if matches!(part,Component::ParentDir) {return Err("parent traversal is forbidden".into());}
        current.push(part.as_os_str());
        if matches!(part,Component::Prefix(_)) {continue;}
        let metadata=std::fs::symlink_metadata(&current).map_err(|error|format!("plain path {}: {error}",current.display()))?;
        #[cfg(windows)]
        {use std::os::windows::fs::MetadataExt; if metadata.file_attributes()&0x400!=0 {return Err("linked path is forbidden".into());}}
        if metadata.file_type().is_symlink() {return Err("linked path is forbidden".into());}
    }
    Ok(())
}
fn root(token:&str) -> Result<PathBuf,String> {
    if !token.starts_with("media-e2e-") || token.len()>96 || !token.bytes().all(|byte|byte.is_ascii_alphanumeric() || byte==b'-') {
        return Err("expected media-e2e directory identifier, not a path".into());
    }
    let workspace=Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).ok_or("workspace missing")?;
    let base=workspace.join("target/tmp");
    plain(&base)?;
    let base=base.canonicalize().map_err(|error|error.to_string())?;
    let root=base.join(token);
    plain(&root)?;
    let root=root.canonicalize().map_err(|error|error.to_string())?;
    if !root.is_dir() || root.parent()!=Some(base.as_path()) {return Err("fixture must be a direct child of target/tmp".into());}
    Ok(root)
}
pub(crate) fn input(root:&Path,name:&str) -> Result<String,String> {
    if !matches!(name,"media.cjs"|"navigation.cjs"|"author.tbl") {return Err("unexpected fixture input".into());}
    let file=root.join(name);
    plain(&file)?;
    String::from_utf8(crabpad_runtime::render::image::read_bounded(&file,4*1024*1024)?).map_err(|error|error.to_string())
}
fn settle(app:&mut VlineApp,font:&mut FontSystem,viewport:(f32,f32),dpi:f32) -> (Tree,VLayout) {
    for _ in 0..8 {
        app.pump_timers();
        let mut tree=app.tree().clone();
        let now=Some(app.host().frame_clock().now());
        if app.resolve_frame_styles(&mut tree,ThemeKind::Light,viewport.0,viewport.1,dpi,&Default::default(),Default::default(),now)>0 {continue;}
        let layout=VLayout::build_with_font(&tree,viewport.0*dpi,viewport.1*dpi,Some(font)).expect("media layout");
        let feedback=app.frame_rects_json_at(&tree,&layout,viewport.0*dpi,viewport.1*dpi,dpi,now);
        if app.set_rects(&feedback)==0 {return (tree,layout);}
    }
    panic!("media callbacks did not settle");
}
pub(crate) fn probe(frame:&(Tree,VLayout),name:&str) -> u32 {
    frame.0.nodes.iter().enumerate().find_map(|(id,node)|node.as_ref().filter(|node|node.prop("data-probe")==Some(name)).map(|_|id as u32)).expect("media probe")
}
pub(crate) fn draw(renderer:&mut Renderer,font:&mut FontSystem,frame:&(Tree,VLayout)) -> Vec<u8> {
    let painted=paint(&frame.0,&frame.1,font);
    let mut scene=Scene::new(font);
    scene.set_background(&painted.quads);scene.set_shadows(&painted.shadows);
    let lines=painted.texts.iter().map(to_line_spec).collect::<Vec<_>>();
    scene.set_lines(&renderer.queue,font,&mut SwashCache::new(),&mut renderer.atlas,&lines);
    renderer.set_draw_order(painted.order.iter().map(|op|match *op {
        PaintOp::Quad(i)=>SceneDraw::Quad(i),PaintOp::Text(i)=>SceneDraw::Text(i),PaintOp::Image(i)=>SceneDraw::Image(i),
        PaintOp::Shadow(i)=>SceneDraw::Shadow(i),PaintOp::Clip(c)=>SceneDraw::Clip(c),
        PaintOp::PushOpacity(a)=>SceneDraw::PushOpacity(a),PaintOp::PopOpacity=>SceneDraw::PopOpacity,
        PaintOp::PushTransform(m)=>SceneDraw::PushTransform(m),PaintOp::PopTransform=>SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(c)=>SceneDraw::PushRoundedClip(c),PaintOp::PopRoundedClip=>SceneDraw::PopRoundedClip,
    }).collect());
    renderer.upload(&mut scene);renderer.ensure_offscreen();renderer.draw(renderer.offscreen_view());renderer.poll_wait();renderer.read_offscreen().2
}
pub(crate) fn save(root:&Path,case:usize,phase:usize,width:u32,height:u32,pixels:&[u8]) {
    plain(root).unwrap();
    let file=std::fs::OpenOptions::new().write(true).create_new(true).open(root.join(format!("media-{case}-{phase}.png"))).unwrap();
    let mut encoder=png::Encoder::new(file,width,height);
    encoder.set_color(png::ColorType::Rgba);encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
}
fn run(token:&str,negative:Option<&str>) -> Result<(),String> {
    let root=root(token)?;
    let source=input(&root,"media.cjs")?;
    let table=input(&root,"author.tbl")?;
    let components=include_str!("../src/vline/native-naive.tbl");
    let mut case=0;
    for dark in [false,true] {
        for reduced in [false,true] {
            for viewport in [(960.0,640.0),(360.0,540.0)] {
                for dpi in [1.0,1.5,2.0] {
                    let host=VlineHost::from_source_with_clock(&source,|_|{},FrameClock::frozen());
                    host.mount("mount","","{}");
                    let mut app=VlineApp::mounted(host,Tree::new());
                    app.tree_mut().styles=StyleSet::new("",components,&table,"");
                    app.tree_mut().styles.dark=dark;
                    app.tree_mut().styles.reduced_motion=if negative==Some("--without-reduced-motion") {false} else {reduced};
                    let mut font=FontSystem::new();
                    let (width,height)=((viewport.0*dpi) as u32,(viewport.1*dpi) as u32);
                    let mut renderer=Renderer::new_offscreen(width,height);
                    let frame=settle(&mut app,&mut font,viewport,dpi);
                    let box_id=probe(&frame,"box");
                    let base=if viewport.0<600.0 {140.0} else {180.0};
                    assert!((frame.1.rects[&box_id].w-base*dpi).abs()<=1.0,"media viewport rule width");
                    save(&root,case,0,width,height,&draw(&mut renderer,&mut font,&frame));
                    let button=probe(&frame,"toggle");
                    let rect=frame.1.rects[&button];
                    let hit=frame.1.hit_test(&frame.0,rect.x+rect.w/2.0,rect.y+rect.h/2.0).expect("media button hit");
                    app.tap(hit,"click",rect.x+rect.w/2.0,rect.y+rect.h/2.0);
                    settle(&mut app,&mut font,viewport,dpi);
                    app.host().frame_clock().advance(Duration::from_millis(100));
                    let frame=settle(&mut app,&mut font,viewport,dpi);
                    let expected=base+if reduced {80.0} else {40.0};
                    assert!((frame.1.rects[&box_id].w-expected*dpi).abs()<=1.0,"media reduced motion or animated width: reduced={reduced} actual={:?} expected={expected}",frame.1.rects[&box_id]);
                    let expected=if reduced {[40,88,232]} else {[136,64,144]};
                    let pixels=draw(&mut renderer,&mut font,&frame);
                    let rect=frame.1.rects[&box_id];
                    let at=(((rect.y+50.0*dpi) as u32*width+(rect.x+80.0*dpi) as u32)*4) as usize;
                    for channel in 0..3 {assert!((pixels[at+channel] as i32-expected[channel]).abs()<=2,"media GPU animation color reduced={reduced}");}
                    let backdrop=if dark {[24,24,28]} else {[240,244,248]};
                    assert_eq!(&pixels[(height as usize-20)*width as usize*4..(height as usize-20)*width as usize*4+3],&backdrop,"media GPU system color scheme");
                    let snapshot:Value=serde_json::from_str(&app.call_str_ret("mediaProbe")).unwrap();
                    assert!((snapshot["rect"]["width"].as_f64().unwrap() as f32-rect.w/dpi).abs()<=0.02,"media DOMRect shares the presented frame");
                    assert_eq!(app.css_deadline().is_none(),reduced,"reduced motion has no CSS wakeups");
                    save(&root,case,1,width,height,&pixels);
                    app.host().frame_clock().advance(Duration::from_millis(100));
                    let frame=settle(&mut app,&mut font,viewport,dpi);
                    assert!((frame.1.rects[&box_id].w-(base+80.0)*dpi).abs()<=1.0,"media animation endpoint");
                    assert!(app.css_deadline().is_none(),"media timeline stops at its endpoint");
                    save(&root,case,2,width,height,&draw(&mut renderer,&mut font,&frame));
                    app.unmount();app.sync();
                    assert_eq!(app.diag(),r#"{"error":"","warn":""}"#);
                    println!("media-native: PASS case={case} dark={dark} reduced={reduced} dpi={dpi} width={} CSS/GPU/DOMRect/timeline/cleanup",viewport.0);
                    case+=1;
                }
            }
        }
    }
    println!("media-native: PASS cases={case}");
    Ok(())
}
fn main() {
    let mut args=std::env::args().skip(1);
    let token=args.next().expect("media token");
    let negative=args.next();
    assert!(args.next().is_none() && negative.as_deref().is_none_or(|value|value=="--without-reduced-motion"),"unexpected media arguments");
    let result=std::thread::Builder::new().stack_size(32*1024*1024).spawn(move||run(&token,negative.as_deref())).unwrap().join();
    if let Err(error)=result.unwrap_or_else(|_|Err("media runtime panicked".into())) {eprintln!("media-native: FAIL {error}");std::process::exit(1);}
}
