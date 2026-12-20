#![cfg(windows)]

use gpui_kit::gpui::{
    self, AppContext, Context, IntoElement, Render, Window, WindowOptions, WindowsAdapterTarget,
    WindowsGraphicsRequest, div,
};
use gpui_windows as _;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

struct View;

impl Render for View {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

// A separate test binary keeps the process-wide compatibility filter local.
#[test]
fn blocked_preferred_and_automatic_hardware_fall_back_before_the_first_window() {
    let first = unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>()
            .unwrap()
            .EnumAdapters1(0)
            .unwrap()
            .GetDesc1()
            .unwrap()
    };
    let request = WindowsGraphicsRequest::Adapter(WindowsAdapterTarget {
        vendor_id: first.VendorId,
        device_id: first.DeviceId,
        sub_sys_id: Some(first.SubSysId),
        pci: None,
    });
    gpui::register_windows_graphics_filter(|_, _, _| false);
    gpui::set_windows_graphics_request(request);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        assert!(gpui::windows_graphics_adapters().is_empty());
        let opened = gpui_kit::open_window(
            WindowOptions {
                show: false,
                focus: false,
                ..Default::default()
            },
            cx,
            move |window, cx| {
                window.defer(cx, move |window, cx| {
                    assert_eq!(gpui::windows_graphics_request(), request);
                    assert!(window.gpu_specs().unwrap().is_software_emulated);
                    assert!(window.render_to_image().is_ok());
                    cx.quit();
                });
                cx.new(|_| View)
            },
        );
        // GPUI opens windows from a task.
        cx.spawn(async move |_| {
            opened.await.unwrap();
        })
        .detach();
    });
}
