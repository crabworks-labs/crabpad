use std::time::{Duration, Instant};
use crabpad_runtime::vline::{VlineApp, Tree, sheet::ThemeKind};

fn fixture(remove: bool) -> VlineApp {
    VlineApp::from_source(&format!(r#"
        let ops='', events=[];
        const op=(...parts)=>{{ops+=parts.join('\x1f')+'\x1e'}};
        globalThis.VLINE={{
          mount(){{op('c',1,'ROOT');for(const id of [2,3]){{op('c',id,'div');op('i',id,1,'-');op('y',id,'opacity','0');op('y',id,'transition','opacity 100ms linear')}}return ''}},
          take(){{const result=ops;ops='';return result}},
          target(){{for(const id of [2,3])op('y',id,'opacity','1');return ''}},
          transitionEvent(raw){{const event=JSON.parse(raw);events.push(event);if({remove} && event.type==='transitionend' && event.id===2)Promise.resolve().then(()=>{{op('r',2);op('r',3)}});return ''}},
          probe(){{return JSON.stringify(events)}},
          diag(){{return '{{"error":"","warn":""}}'}},unmount(){{return ''}}
        }};
    "#), None, None)
}

fn resolve(app: &mut VlineApp, now: Option<Instant>) -> (Tree, usize) {
    let mut tree = app.tree().clone();
    let changed = app.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 1.0,
        &Default::default(), Default::default(), now);
    (tree, changed)
}

fn events(app: &VlineApp) -> Vec<serde_json::Value> { serde_json::from_str(&app.call_str_ret("probe")).unwrap() }

#[test]
fn quickjs_transition_callbacks_replay_microtasks_before_the_next_target_and_layout() {
    let mut app = fixture(true);
    let start = Instant::now();
    resolve(&mut app, Some(start));
    app.call_void("target");
    let (tree, changed) = resolve(&mut app, Some(start));
    assert_eq!(changed, 0);
    assert_eq!(tree.get(2).unwrap().style.opacity, Some(0.0));
    assert_eq!(events(&app).iter().map(|e| (e["id"].as_u64().unwrap(), e["type"].as_str().unwrap())).collect::<Vec<_>>(),
        [(2, "transitionrun"), (2, "transitionstart"), (3, "transitionrun"), (3, "transitionstart")]);
    assert!(app.css_deadline().is_some());
    let (_, changed) = resolve(&mut app, Some(start + Duration::from_millis(100)));
    assert!(changed > 0, "callback removals must invalidate this geometry pass");
    assert!(app.tree().get(2).is_none() && app.tree().get(3).is_none());
    let (tree, changed) = resolve(&mut app, Some(start + Duration::from_millis(100)));
    assert!(tree.get(2).is_none());
    assert_eq!(changed, 0);
    assert_eq!(app.css_deadline(), None);
    let ends = events(&app).into_iter().filter(|e| e["type"] == "transitionend").collect::<Vec<_>>();
    assert_eq!(ends.len(), 1, "the first callback removed the later event target");
    assert_eq!(ends[0]["id"], 2);
    assert_eq!(ends[0]["propertyName"], "opacity");
    assert_eq!(ends[0]["elapsedTime"], 0.1);
}

#[test]
fn offscreen_resolution_does_not_reseed_or_advance_the_live_timeline() {
    let mut app = fixture(false);
    let start = Instant::now();
    resolve(&mut app, Some(start));
    app.call_void("target");
    resolve(&mut app, Some(start));
    let deadline = app.css_deadline();
    let count = events(&app).len();
    assert_eq!(resolve(&mut app, None).0.get(2).unwrap().style.opacity, Some(1.0));
    assert_eq!(events(&app).len(), count);
    assert_eq!(app.css_deadline(), deadline);
    assert_eq!(resolve(&mut app, Some(start + Duration::from_millis(50))).0.get(2).unwrap().style.opacity, Some(0.5));
    app.unmount();
    assert_eq!(app.css_deadline(), None);
    resolve(&mut app, Some(start + Duration::from_secs(60)));
    assert_eq!(events(&app).len(), count, "unmount cannot reenter transition callbacks");
}
