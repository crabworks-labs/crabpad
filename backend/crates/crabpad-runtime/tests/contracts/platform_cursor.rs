#[cfg(windows)]
#[test]
fn native_drop_cursor_is_read_from_the_os_in_client_physical_coordinates_without_moving_it() {
    use winit::application::ApplicationHandler;
    use winit::event_loop::{ActiveEventLoop, EventLoop};
    use winit::platform::windows::EventLoopBuilderExtWindows;
    use winit::window::Window;
    #[repr(C)] struct Point { x: i32, y: i32 }
    #[link(name = "user32")]
    unsafe extern "system" { fn GetCursorPos(point: *mut Point) -> i32; }
    struct Probe { result: Option<Result<(), String>> }
    impl ApplicationHandler for Probe {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            let result = (|| {
                let window = events.create_window(Window::default_attributes().with_visible(false)
                    .with_position(winit::dpi::PhysicalPosition::new(120, 160))
                    .with_inner_size(winit::dpi::PhysicalSize::new(200, 100))).map_err(|error| error.to_string())?;
                let client = crabpad_runtime::platform::cursor_in_client(&window)?;
                let origin = window.inner_position().map_err(|error| error.to_string())?;
                let mut point = Point { x: 0, y: 0 };
                if unsafe { GetCursorPos(&mut point) } == 0 { return Err("independent OS cursor read failed".into()); }
                if client != [point.x as f32 - origin.x as f32, point.y as f32 - origin.y as f32] {
                    return Err(format!("client cursor={client:?}; screen=({},{}); origin={origin:?}", point.x, point.y));
                }
                Ok(())
            })();
            self.result = Some(result);
            events.exit();
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: winit::window::WindowId, _: winit::event::WindowEvent) {}
    }
    let mut builder = EventLoop::builder();
    builder.with_any_thread(true);
    let events = builder.build().unwrap();
    let mut probe = Probe { result: None };
    events.run_app(&mut probe).unwrap();
    probe.result.expect("hidden native cursor probe must execute").unwrap();
}
