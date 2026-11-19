#[path="media.rs"]
mod fixture;
use fixture::*;
use crabpad_runtime::{input::{focusable,tab_order},vline::{VlineApp,VLayout,Tree,StyleSet,host::{VlineHost,FrameClock},sheet::ThemeKind}};
use cosmic_text::FontSystem;
use serde_json::{json,Value};
use std::{path::Path,time::Duration};

fn snapshot(app:&VlineApp) -> Value {serde_json::from_str(&app.call_str_ret("navigationProbe")).unwrap()}
fn focus(app:&mut VlineApp,id:Option<u32>) {
    let previous=snapshot(app)["active"].as_u64().map(|id|id as u32);
    if previous==id{return;}
    if let Some(previous)=previous {for kind in ["blur","focusout"] {app.call_str_ret_arg("input",&json!({"id":previous,"type":kind,"relatedTargetId":id}).to_string());}}
    if let Some(id)=id {for kind in ["focus","focusin"] {app.call_str_ret_arg("input",&json!({"id":id,"type":kind,"relatedTargetId":previous}).to_string());}}
}
fn settle(app:&mut VlineApp,font:&mut FontSystem,dpi:f32,scroll:&mut crabpad_runtime::scroll::ScrollState) -> (Tree,VLayout) {
    for _ in 0..8 {
        app.pump_timers();scroll.consume_requests(app.tree_mut(),dpi).unwrap();
        let mut tree=app.tree().clone();
        let active=snapshot(app)["active"].as_u64().map(|id|id as u32);
        let now=Some(app.host().frame_clock().now());
        if app.resolve_frame_styles(&mut tree,ThemeKind::Light,960.0,640.0,dpi,&Default::default(),
            crabpad_runtime::vline::tree::PointerState{focus:active,..Default::default()},now)>0 {continue;}
        if let Some(id)=app.take_focus_request() {
            if focusable(&tree,id) && active!=Some(id) {focus(app,Some(id));continue;}
        }
        let mut layout=VLayout::build_with_font(&tree,960.0*dpi,640.0*dpi,Some(font)).expect("navigation layout");
        scroll.apply(&tree,&mut layout);
        let feedback=app.frame_rects_json_at(&tree,&layout,960.0*dpi,640.0*dpi,dpi,now);
        if app.set_rects(&feedback)==0 {return(tree,layout);}
    }
    panic!("navigation callbacks did not settle: {}",app.diag());
}
fn advance(app:&mut VlineApp,font:&mut FontSystem,dpi:f32,scroll:&mut crabpad_runtime::scroll::ScrollState) -> (Tree,VLayout) {
    for _ in 0..24 {app.host().frame_clock().advance(Duration::from_millis(16));settle(app,font,dpi,scroll);}
    settle(app,font,dpi,scroll)
}
fn subtree(tree:&Tree,id:u32) -> Vec<u32> {
    let mut pending=vec![id];let mut ids=Vec::new();
    while let Some(id)=pending.pop() {if ids.contains(&id){continue;}if let Some(node)=tree.get(id){ids.push(id);pending.extend(&node.children);}}
    ids
}
fn key(app:&mut VlineApp,frame:&(Tree,VLayout),name:&str) {
    let id=snapshot(app)["active"].as_u64().map(|id|id as u32).unwrap_or(frame.0.root.unwrap());
    app.call_str_ret_arg("input",&json!({"id":id,"type":"keydown","key":name,"code":name}).to_string());
}
fn visible(frame:&(Tree,VLayout),class:&str) -> Vec<u32> {frame.0.node_ids_with_class(class).into_iter().filter(|id|frame.1.rects.contains_key(id)).collect()}
fn tap(app:&mut VlineApp,frame:&(Tree,VLayout),id:u32) {
    let rect=frame.1.rects[&id];
    let point=frame.1.transform(id).point([rect.x+rect.w/2.0,rect.y+rect.h/2.0]);
    let hit=frame.1.hit_test(&frame.0,point[0],point[1]).expect("navigation clickable hit");
    assert!(subtree(&frame.0,id).contains(&hit),"navigation hit={hit} expected={id}");
    app.tap(hit,"click",point[0],point[1]);
}
fn run(root:&Path,negative:Option<&str>) -> Result<(),String> {
    let source=fixture::input(root,"navigation.cjs")?;let css=fixture::input(root,"author.tbl")?;
    let mut case=0;
    for dark in [false,true] {for dpi in [1.0,1.5,2.0] {
        let host=VlineHost::from_source_with_clock(&source,|_|{},FrameClock::frozen());host.mount("mount","",&json!({"dark":dark,"keyboard":negative!=Some("--without-keyboard")}).to_string());
        let mut app=VlineApp::mounted(host,Tree::new());app.tree_mut().styles=StyleSet::new("",include_str!("../src/vline/native-naive.tbl"),&css,"");
        let mut font=FontSystem::new();let mut scroll=Default::default();
        let mut renderer=crabpad_runtime::render::Renderer::new_offscreen((960.0*dpi) as u32,(640.0*dpi) as u32);
        let frame=settle(&mut app,&mut font,dpi,&mut scroll);
        let select=fixture::probe(&frame,"select");
        let candidates=tab_order(&frame.0);
        let target=candidates.into_iter().find(|id|subtree(&frame.0,select).contains(id)).expect("select tabbable target");
        focus(&mut app,Some(target));
        let frame=settle(&mut app,&mut font,dpi,&mut scroll);
        key(&mut app,&frame,"ArrowDown");
        let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        assert_eq!(visible(&frame,"n-base-select-option").len(),4,"navigation original select options rendered");
        fixture::save(root,case,0,(960.0*dpi) as u32,(640.0*dpi) as u32,&fixture::draw(&mut renderer,&mut font,&frame));
        key(&mut app,&frame,"ArrowDown");
        let frame=settle(&mut app,&mut font,dpi,&mut scroll);
        key(&mut app,&frame,"Enter");
        let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        assert_eq!(snapshot(&app)["value"],json!("bravo"),"navigation select skips disabled option via keys");
        assert!(visible(&frame,"n-base-select-menu").is_empty(),"navigation Enter closes select menu");
        fixture::save(root,case,1,(960.0*dpi) as u32,(640.0*dpi) as u32,&fixture::draw(&mut renderer,&mut font,&frame));
        key(&mut app,&frame,"ArrowDown");
        let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        key(&mut app,&frame,"Escape");
        let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        assert!(visible(&frame,"n-base-select-menu").is_empty(),"navigation Escape closes select menu");
        assert_eq!(snapshot(&app)["value"],json!("bravo"));
        let locked=fixture::probe(&frame,"locked");
        assert!(tab_order(&frame.0).into_iter().all(|id|!subtree(&frame.0,locked).contains(&id)),"navigation disabled select is excluded from tab order");
        fixture::save(root,case,2,(960.0*dpi) as u32,(640.0*dpi) as u32,&fixture::draw(&mut renderer,&mut font,&frame));
        let menu=fixture::probe(&frame,"menu");focus(&mut app,Some(menu));tap(&mut app,&frame,menu);
        let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        assert!(snapshot(&app)["menuShow"].as_bool().unwrap(),"navigation dropdown opens");
        key(&mut app,&frame,"ArrowDown");let frame=settle(&mut app,&mut font,dpi,&mut scroll);
        key(&mut app,&frame,"ArrowDown");let frame=settle(&mut app,&mut font,dpi,&mut scroll);
        key(&mut app,&frame,"ArrowRight");let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        fixture::save(root,case,3,(960.0*dpi) as u32,(640.0*dpi) as u32,&fixture::draw(&mut renderer,&mut font,&frame));
        key(&mut app,&frame,"Enter");let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        assert_eq!(snapshot(&app)["menuValue"],json!("child-one"),"navigation right arrow enters a submenu and Enter selects its first child");
        assert_eq!(snapshot(&app)["menuShow"],json!(false),"navigation selected dropdown closes");
        fixture::save(root,case,4,(960.0*dpi) as u32,(640.0*dpi) as u32,&fixture::draw(&mut renderer,&mut font,&frame));
        tap(&mut app,&frame,menu);let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        key(&mut app,&frame,"Escape");let frame=advance(&mut app,&mut font,dpi,&mut scroll);
        assert_eq!(snapshot(&app)["menuShow"],json!(false));
        fixture::save(root,case,5,(960.0*dpi) as u32,(640.0*dpi) as u32,&fixture::draw(&mut renderer,&mut font,&frame));
        app.unmount();app.sync();assert_eq!(app.timer_wait_ms(),"-1");assert_eq!(app.diag(),r#"{"error":"","warn":""}"#);
        println!("navigation-native: PASS case={case} dark={dark} dpi={dpi} select/disabled/menu/submenu/keys/GPU/cleanup");case+=1;
    }}
    println!("navigation-native: PASS cases={case}");Ok(())
}
fn main() {
    let mut args=std::env::args().skip(1);
    let token=args.next().expect("navigation token");
    let negative=args.next();
    assert!(args.next().is_none() && negative.as_deref().is_none_or(|value|value=="--without-keyboard"),"unexpected navigation arguments");
    let result=std::thread::Builder::new().stack_size(32*1024*1024).spawn(move||{
        if !token.starts_with("navigation-e2e-") || token.len()>96 || !token.bytes().all(|byte|byte.is_ascii_alphanumeric()||byte==b'-') {
            return Err("expected navigation-e2e directory identifier, not a path".into());
        }
        let workspace=Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).ok_or("workspace missing")?;
        let root=workspace.join("target/tmp").join(token);fixture::plain(&root)?;run(&root,negative.as_deref())
    }).unwrap().join();
    if let Err(error)=result.unwrap_or_else(|_|Err("navigation runtime panicked".into())) {eprintln!("navigation-native: FAIL {error}");std::process::exit(1);}
}
