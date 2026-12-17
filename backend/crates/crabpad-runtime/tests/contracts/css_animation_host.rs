use std::time::{Duration, Instant};
use crabpad_runtime::vline::{VlineApp, Tree, sheet::ThemeKind};

fn fixture(remove_on_end: bool) -> VlineApp {
    let mut app = VlineApp::from_source(&format!(r#"
        let ops='', events=[];
        const op=(...parts)=>{{ops+=parts.join('\x1f')+'\x1e'}};
        globalThis.VLINE={{
          mount(){{op('c',1,'ROOT');for(const id of [2,3]){{op('c',id,'div');op('i',id,1,'-');op('y',id,'animation','spin 100ms linear')}}return ''}},
          take(){{const result=ops;ops='';return result}},
          animationEvent(raw){{const event=JSON.parse(raw);events.push(event);if({remove_on_end} && event.type==='animationend' && event.id===2)Promise.resolve().then(()=>{{op('r',2);op('r',3)}});return ''}},
          probe(){{return JSON.stringify(events)}},
          diag(){{return '{{"error":"","warn":""}}'}},unmount(){{return ''}}
        }};
    "#), None, None);
    app.tree_mut().styles = crabpad_runtime::vline::cssrules::StyleSet::new("", "",
        "@spin\t0\topacity\t0\n@spin\t10000\topacity\t1\n", "");
    app
}

fn resolve(app: &mut VlineApp, now: Option<Instant>) -> (Tree, usize) {
    let mut tree = app.tree().clone();
    let changed = app.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 1.0,
        &Default::default(), Default::default(), now);
    (tree, changed)
}

fn events(app: &VlineApp) -> Vec<(u64, String, String, u64)> {
    serde_json::from_str::<Vec<serde_json::Value>>(&app.call_str_ret("probe")).unwrap().into_iter()
        .map(|e| (e["id"].as_u64().unwrap(), e["type"].as_str().unwrap().to_string(),
            e["animationName"].as_str().unwrap().to_string(),
            (e["elapsedTime"].as_f64().unwrap() * 1000.0).round() as u64)).collect()
}

#[test]
fn quickjs_animation_callbacks_replay_microtasks_before_the_next_frame() {
    let mut app = fixture(true);
    let start = Instant::now();
    resolve(&mut app, Some(start));
    assert_eq!(events(&app), [(2, "animationstart".to_string(), "spin".to_string(), 0),
        (3, "animationstart".to_string(), "spin".to_string(), 0)]);
    let (tree, _) = resolve(&mut app, Some(start + Duration::from_millis(50)));
    assert_eq!(tree.get(2).unwrap().style.opacity, Some(0.5));
    let (_, changed) = resolve(&mut app, Some(start + Duration::from_millis(100)));
    assert!(changed > 0, "the end callback removed both nodes in microtasks");
    assert!(app.tree().get(2).is_none() && app.tree().get(3).is_none());
    let ends = events(&app).into_iter().filter(|(_, kind, _, _)| kind == "animationend").collect::<Vec<_>>();
    assert_eq!(ends, [(2, "animationend".to_string(), "spin".to_string(), 100)], "the first end callback removed the later target");
    assert_eq!(app.css_deadline(), None);
}

#[test]
fn offscreen_resolution_and_unmount_do_not_reenter_animation_callbacks() {
    let mut app = fixture(false);
    let start = Instant::now();
    resolve(&mut app, Some(start));
    let count = events(&app).len();
    let deadline = app.css_deadline();
    assert_eq!(resolve(&mut app, None).0.get(2).unwrap().style.opacity.unwrap_or(1.0), 1.0,
        "offscreen frozen resolution shows the base value");
    assert_eq!(events(&app).len(), count);
    assert_eq!(app.css_deadline(), deadline);
    resolve(&mut app, Some(start + Duration::from_millis(100)));
    assert_eq!(events(&app).len(), count + 2, "both ends fire exactly once");
    assert!(app.css_deadline().is_none());
    app.unmount();
    resolve(&mut app, Some(start + Duration::from_secs(60)));
    assert_eq!(events(&app).len(), count + 2, "unmount cannot reenter animation callbacks");
}

#[test]
fn shipped_naive_keyframes_drive_ripple_and_loading_motion_and_stop_on_removal() {
    let table = include_str!("../../src/vline/native-naive.tbl");
    let missing = table.lines().filter(|line| !line.starts_with('@')).collect::<Vec<_>>().join("\n");
    for (table, present) in [(missing.as_str(), false), (table, true)] {
        let mut app = VlineApp::from_source(r#"
            let ops='', events=[];
            const op=(...parts)=>{ops+=parts.join('\x1f')+'\x1e'};
            globalThis.VLINE={
              mount(){
                op('c',1,'ROOT');
                for(const [id,parent,classes] of [[2,1,'n-spin n-spin--rotate'],[3,1,'n-base-loading'],
                    [4,3,'n-base-loading__container'],[5,1,'n-button'],[6,5,'n-base-wave n-base-wave--active']]){
                  op('c',id,'div');op('i',id,parent,'-');op('p',id,'class',classes);
                }
                for(const [name,value] of Object.entries({'--n-ripple-duration':'120ms',
                    '--n-bezier-ease-out':'linear','--n-ripple-color':'#ff0000','--n-wave-opacity':'.6'}))op('y',5,name,value);
                return '';
              },
              take(){const result=ops;ops='';return result},
              animationEvent(raw){events.push(JSON.parse(raw));return ''},
              probe(){return JSON.stringify(events)},
              diag(){return '{"error":"","warn":""}'},unmount(){return ''}
            };
        "#, None, None);
        app.tree_mut().styles = crabpad_runtime::vline::cssrules::StyleSet::new("", table, "", "");
        let start = Instant::now();
        resolve(&mut app, Some(start));
        if !present {
            assert!(events(&app).is_empty(), "animation declarations without their bodies must not run");
            assert_eq!(app.css_deadline(), None, "missing keyframes cannot create perpetual wakeups");
            let (tree, _) = resolve(&mut app, Some(start + Duration::from_millis(60)));
            assert!(tree.get(6).unwrap().style.opacity.is_none(), "negative control: no ripple interpolation");
            continue;
        }
        let starts = events(&app);
        assert_eq!(starts.iter().map(|(id, _, name, _)| (*id, name.as_str())).collect::<Vec<_>>(),
            [(2, "spin-rotate"), (4, "rotator"), (6, "button-wave-spread"), (6, "button-wave-opacity")]);
        let (tree, _) = resolve(&mut app, Some(start + Duration::from_millis(60)));
        let ripple = &tree.get(6).unwrap().style;
        assert!((ripple.opacity.unwrap_or(1.0) - 0.3).abs() < 0.0001, "real ripple midpoint: {ripple:?}");
        assert_eq!(ripple.box_shadow.len(), 1);
        assert!((ripple.box_shadow[0].spread - 2.25).abs() < 0.0001, "real ripple spread: {:?}", ripple.box_shadow);
        assert_eq!(ripple.box_shadow[0].color, [1.0, 0.0, 0.0, 1.0], "ripple colour uses this instance's CSS variables");
        for (id, ms) in [(2, 500), (4, 750)] {
            let (tree, _) = resolve(&mut app, Some(start + Duration::from_millis(ms)));
            let matrix = tree.get(id).unwrap().style.transform.as_ref().unwrap().resolve([32.0, 32.0]).unwrap();
            assert!(matrix.0[0].abs() < 0.0001 && (matrix.0[1] - 1.0).abs() < 0.0001,
                "real loading quarter turn: id={id} t={ms} matrix={matrix:?}");
        }
        assert!(app.css_deadline().is_some(), "visible infinite loading still needs frames");
        app.tree_mut().replay(&crabpad_runtime::vline::parse_ops("r\x1f2\x1er\x1f3\x1er\x1f5"));
        resolve(&mut app, Some(start + Duration::from_millis(750)));
        assert_eq!(app.css_deadline(), None, "removing all animated owners stops native frames");
        println!("naive-keyframes: PASS ripple midpoint/spread/loading rotations/removal; missing-body control stays static");
    }
}
