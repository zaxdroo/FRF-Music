use crate::ui::FrfNativeApp;
use egui::{
    Context, DeferredViewportUiCallback, ViewportBuilder, ViewportCommand, ViewportEvent,
    ViewportId, ViewportIdMap, ViewportInfo, ViewportOutput,
};
use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
use egui_winit::ActionRequested;
use softbuffer::SoftBufferError;
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::window::{Window, WindowId};

/// Set by the close button of the app's own title bar.
pub static CLOSE_CLICKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[derive(Debug)]
enum UserEvent {
    RequestRepaint {
        viewport_id: ViewportId,
        when: Instant,
        cumulative_pass_nr: u64,
    },
    HostWake(crate::win_integration::HostWakeEvent),
}

struct ViewportState {
    // Field drop order matters: surface before window.
    surface: softbuffer::Surface<OwnedDisplayHandle, Rc<Window>>,
    last_surface_size: Option<(u32, u32)>,
    egui_winit: egui_winit::State,
    window: Rc<Window>,
    builder: ViewportBuilder,
    info: ViewportInfo,
    viewport_ui_cb: Option<Arc<DeferredViewportUiCallback>>,
    actions_requested: Vec<ActionRequested>,
}

struct SwHost<F>
where
    F: FnOnce(&Context) -> FrfNativeApp,
{
    egui_ctx: Context,
    renderer: EguiSoftwareRender,
    softbuffer_context: softbuffer::Context<OwnedDisplayHandle>,
    root_builder: ViewportBuilder,
    app_factory: Option<F>,
    app: Option<FrfNativeApp>,
    viewports: HashMap<ViewportId, ViewportState>,
    window_to_viewport: HashMap<WindowId, ViewportId>,
    pending_repaints: HashMap<ViewportId, Instant>,
    exiting: bool,
}

impl<F> SwHost<F>
where
    F: FnOnce(&Context) -> FrfNativeApp,
{
    fn new(
        egui_ctx: Context,
        softbuffer_context: softbuffer::Context<OwnedDisplayHandle>,
        root_builder: ViewportBuilder,
        app_factory: F,
    ) -> Self {
        Self {
            egui_ctx,
            // Direct SIMD rasterization (`with_caching(false)`) draws straight into softbuffer's
            // surface with ZERO duplicate canvas buffer and ZERO cached_primitives RGBA bitmaps
            // (~50-80 MB RAM saved and zero per-frame primitive cache heap churn!).
            renderer: EguiSoftwareRender::new(ColorFieldOrder::Bgra).with_caching(false),
            softbuffer_context,
            root_builder,
            app_factory: Some(app_factory),
            app: None,
            viewports: HashMap::new(),
            window_to_viewport: HashMap::new(),
            pending_repaints: HashMap::new(),
            exiting: false,
        }
    }

    fn create_viewport_window(
        &mut self,
        el: &ActiveEventLoop,
        id: ViewportId,
        mut builder: ViewportBuilder,
        viewport_ui_cb: Option<Arc<DeferredViewportUiCallback>>,
    ) -> Result<(), String> {
        if builder.icon.is_none() {
            builder.icon = self
                .viewports
                .get(&ViewportId::ROOT)
                .and_then(|vp| vp.builder.icon.clone());
        }

        let resizable = builder.resizable.take().unwrap_or(true);
        let window = egui_winit::create_window(&self.egui_ctx, el, &builder)
            .map_err(|e| format!("create_window failed: {e}"))?;
        builder.resizable = Some(resizable);
        window.set_resizable(resizable);

        let window = Rc::new(window);
        #[cfg(windows)]
        if id == ViewportId::ROOT {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle() {
                if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    crate::win_integration::init_smtc_for_hwnd(win32.hwnd.get());
                }
            }
        }
        let surface = softbuffer::Surface::new(&self.softbuffer_context, window.clone())
            .map_err(|e: SoftBufferError| format!("softbuffer surface failed: {e}"))?;

        let egui_winit = egui_winit::State::new(
            self.egui_ctx.clone(),
            id,
            &*window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &self.egui_ctx, &window, true);

        let win_id = window.id();
        window.request_redraw();

        self.window_to_viewport.insert(win_id, id);
        self.viewports.insert(
            id,
            ViewportState {
                surface,
                last_surface_size: None,
                egui_winit,
                window,
                builder,
                info,
                viewport_ui_cb,
                actions_requested: Vec::new(),
            },
        );
        Ok(())
    }

    fn redraw_viewport(&mut self, el: &ActiveEventLoop, viewport_id: ViewportId) {
        if self.exiting {
            return;
        }
        let Some(app) = self.app.as_mut() else {
            return;
        };

        // Update viewport metadata for all active windows so egui sees accurate positions/sizes/events.
        let ids: Vec<ViewportId> = self.viewports.keys().copied().collect();
        for id in ids {
            if let Some(vp) = self.viewports.get_mut(&id) {
                egui_winit::update_viewport_info(&mut vp.info, &self.egui_ctx, &vp.window, false);
            }
        }

        let all_info: ViewportIdMap<ViewportInfo> = self
            .viewports
            .iter()
            .map(|(&id, vp)| (id, vp.info.clone()))
            .collect();

        let (raw_input, viewport_ui_cb) = {
            let Some(vp) = self.viewports.get_mut(&viewport_id) else {
                return;
            };
            vp.info.events.clear();
            let mut raw = vp.egui_winit.take_egui_input(&vp.window);
            raw.viewports = all_info;
            (raw, vp.viewport_ui_cb.clone())
        };

        let full_output = if let Some(cb) = viewport_ui_cb {
            self.egui_ctx.run_ui(raw_input, |ui| cb(ui))
        } else {
            self.egui_ctx.run_ui(raw_input, |ui| app.update(ui))
        };

        // Reconcile viewports emitted during this pass.
        if viewport_id == ViewportId::ROOT {
            let stale: Vec<ViewportId> = self
                .viewports
                .keys()
                .copied()
                .filter(|id| *id != ViewportId::ROOT && !full_output.viewport_output.contains_key(id))
                .collect();
            for dead_id in stale {
                if let Some(vp) = self.viewports.remove(&dead_id) {
                    self.window_to_viewport.remove(&vp.window.id());
                }
                self.pending_repaints.remove(&dead_id);
            }
        }

        for (id, vp_out) in full_output.viewport_output {
            let ViewportOutput {
                parent: _,
                class: _,
                builder,
                viewport_ui_cb,
                mut commands,
                repaint_delay: _,
            } = vp_out;

            if !self.viewports.contains_key(&id) {
                let _ = self.create_viewport_window(el, id, builder, viewport_ui_cb);
                continue;
            }

            let cancel_close = commands
                .iter()
                .any(|c| matches!(c, ViewportCommand::CancelClose));

            let mut close_root = false;
            if let Some(vp) = self.viewports.get_mut(&id) {
                if id != ViewportId::ROOT && viewport_ui_cb.is_some() {
                    vp.viewport_ui_cb = viewport_ui_cb;
                }
                let (mut patch_cmds, _recreate) = vp.builder.patch(builder);
                patch_cmds.append(&mut commands);

                let restore_root = id == ViewportId::ROOT
                    && patch_cmds
                        .iter()
                        .any(|c| matches!(c, ViewportCommand::Visible(true) | ViewportCommand::Focus));

                egui_winit::process_viewport_commands(
                    &self.egui_ctx,
                    &mut vp.info,
                    patch_cmds,
                    &vp.window,
                    &mut vp.actions_requested,
                );

                if restore_root {
                    vp.window.set_visible(true);
                    vp.window.set_minimized(false);
                    vp.window.focus_window();
                    vp.info.minimized = Some(false);
                }

                if id == ViewportId::ROOT
                    && !cancel_close
                    && vp.info.events.contains(&ViewportEvent::Close)
                {
                    close_root = true;
                }
            }
            if close_root {
                self.force_exit(el);
                return;
            }
        }

        let Some(vp) = self.viewports.get_mut(&viewport_id) else {
            return;
        };

        vp.egui_winit
            .handle_platform_output(&vp.window, full_output.platform_output);

        for action in vp.actions_requested.drain(..) {
            match action {
                ActionRequested::Cut => vp.egui_winit.egui_input_mut().events.push(egui::Event::Cut),
                ActionRequested::Copy => vp.egui_winit.egui_input_mut().events.push(egui::Event::Copy),
                ActionRequested::Paste => {
                    if let Some(contents) = vp.egui_winit.clipboard_text() {
                        let contents = contents.replace("\r\n", "\n");
                        if !contents.is_empty() {
                            vp.egui_winit
                                .egui_input_mut()
                                .events
                                .push(egui::Event::Paste(contents));
                        }
                    }
                }
                ActionRequested::Screenshot(_) => {}
            }
        }

        let size = vp.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if vp.window.is_visible() == Some(false) || vp.window.is_minimized() == Some(true) {
            return;
        }

        let clipped = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        let cur_dims = (w.get(), h.get());
        if vp.last_surface_size != Some(cur_dims) {
            if vp.surface.resize(w, h).is_err() {
                return;
            }
            vp.last_surface_size = Some(cur_dims);
        }
        let Ok(mut buffer) = vp.surface.buffer_mut() else {
            return;
        };
        buffer.fill(0);

        let mut buf_ref = BufferMutRef::new(
            bytemuck::cast_slice_mut(&mut buffer),
            w.get() as usize,
            h.get() as usize,
        );
        self.renderer.render(
            &mut buf_ref,
            &clipped,
            &full_output.textures_delta,
            full_output.pixels_per_point,
        );
        let _ = buffer.present();
    }

    fn restore_root_window(&mut self) {
        if let Some(vp) = self.viewports.get_mut(&ViewportId::ROOT) {
            vp.window.set_visible(true);
            vp.window.set_minimized(false);
            vp.window.focus_window();
            vp.info.minimized = Some(false);
            vp.window.request_redraw();
        }
    }

    /// Hides to the tray when that setting is on, otherwise quits.
    fn close_root_window(&mut self, el: &ActiveEventLoop) {
        if crate::win_integration::is_close_to_tray()
            && !crate::win_integration::is_force_quit_requested()
        {
            if let Some(vp) = self.viewports.get(&ViewportId::ROOT) {
                vp.window.set_visible(false);
            }
            if let Some(app) = self.app.as_ref() {
                app.trim_memory_for_background();
            }
            crate::win_integration::trim_process_working_set();
            return;
        }
        self.force_exit(el);
    }

    fn force_exit(&mut self, el: &ActiveEventLoop) {
        if self.exiting {
            return;
        }
        if let Some(app) = self.app.as_ref() {
            app.on_exit();
        }
        self.exiting = true;
        el.exit();
    }
}

impl<F> ApplicationHandler<UserEvent> for SwHost<F>
where
    F: FnOnce(&Context) -> FrfNativeApp,
{
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.viewports.contains_key(&ViewportId::ROOT) {
            return;
        }
        let builder = self.root_builder.clone();
        if let Err(err) = self.create_viewport_window(el, ViewportId::ROOT, builder, None) {
            eprintln!("sw_host init error: {err}");
            el.exit();
            return;
        }
        if let Some(factory) = self.app_factory.take() {
            self.app = Some(factory(&self.egui_ctx));
        }
        crate::win_integration::flush_pending_tray_tooltip();
        if let Some(root) = self.viewports.get(&ViewportId::ROOT) {
            root.window.request_redraw();
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::RequestRepaint {
                viewport_id,
                when,
                cumulative_pass_nr,
            } => {
                let current_pass_nr = self.egui_ctx.cumulative_pass_nr_for(viewport_id);
                if current_pass_nr != cumulative_pass_nr
                    && current_pass_nr != cumulative_pass_nr + 1
                {
                    return;
                }
                if when <= Instant::now() {
                    if let Some(vp) = self.viewports.get(&viewport_id) {
                        vp.window.request_redraw();
                    }
                } else {
                    self.pending_repaints
                        .entry(viewport_id)
                        .and_modify(|existing| {
                            if when < *existing {
                                *existing = when;
                            }
                        })
                        .or_insert(when);
                }
            }
            UserEvent::HostWake(ev) => match ev {
                crate::win_integration::HostWakeEvent::ShowMain => {
                    let _ = crate::win_integration::take_pending_show_main_window();
                    self.restore_root_window();
                }
                crate::win_integration::HostWakeEvent::ForceQuit => {
                    self.force_exit(el);
                }
                crate::win_integration::HostWakeEvent::WakeShell => {
                    let hidden = self
                        .viewports
                        .get(&ViewportId::ROOT)
                        .and_then(|vp| vp.window.is_visible())
                        == Some(false);
                    if hidden {
                        self.redraw_viewport(el, ViewportId::ROOT);
                    } else if let Some(vp) = self.viewports.get(&ViewportId::ROOT) {
                        vp.window.request_redraw();
                    }
                }
                crate::win_integration::HostWakeEvent::TrayTooltipUpdated => {
                    crate::win_integration::flush_pending_tray_tooltip();
                }
                crate::win_integration::HostWakeEvent::ThemeIconUpdated => {
                    if let Some((bg, fg)) = crate::win_integration::take_pending_theme_icon() {
                        if let Some((rgba, w, h)) =
                            crate::win_integration::render_themed_icon_rgba(
                                crate::APP_ICON_PNG,
                                bg,
                                fg,
                            )
                        {
                            crate::win_integration::set_tray_icon_rgba(rgba.clone(), w, h);
                            if let Ok(winit_ico) =
                                winit::window::Icon::from_rgba(rgba.clone(), w, h)
                            {
                                let egui_ico = Arc::new(egui::IconData {
                                    rgba,
                                    width: w,
                                    height: h,
                                });
                                for vp in self.viewports.values_mut() {
                                    vp.window.set_window_icon(Some(winit_ico.clone()));
                                    vp.builder.icon = Some(egui_ico.clone());
                                }
                            }
                        }
                    }
                }
            },
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        if el.exiting() || self.exiting {
            return;
        }
        let Some(&viewport_id) = self.window_to_viewport.get(&window_id) else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => {
                if viewport_id == ViewportId::ROOT {
                    self.close_root_window(el);
                } else if let Some(vp) = self.viewports.get_mut(&viewport_id) {
                    vp.info.events.push(ViewportEvent::Close);
                    vp.window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                self.pending_repaints.remove(&viewport_id);
                let skip = self.viewports.get(&viewport_id).is_some_and(|vp| {
                    vp.window.is_visible() == Some(false) || vp.window.is_minimized() == Some(true)
                });
                if !skip {
                    self.redraw_viewport(el, viewport_id);
                }
                if CLOSE_CLICKED.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    self.close_root_window(el);
                }
            }
            WindowEvent::Resized(new_size) => {
                if viewport_id == ViewportId::ROOT && (new_size.width == 0 || new_size.height == 0) {
                    if let Some(app) = self.app.as_ref() {
                        app.trim_memory_for_background();
                    }
                    crate::win_integration::trim_process_working_set();
                }
                if let Some(vp) = self.viewports.get_mut(&viewport_id) {
                    let resp = vp.egui_winit.on_window_event(&vp.window, &WindowEvent::Resized(new_size));
                    if resp.repaint && new_size.width > 0 && new_size.height > 0 {
                        vp.window.request_redraw();
                    }
                }
            }
            other => {
                if let Some(vp) = self.viewports.get_mut(&viewport_id) {
                    let resp = vp.egui_winit.on_window_event(&vp.window, &other);
                    if resp.repaint {
                        vp.window.request_redraw();
                    }
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if el.exiting() || self.exiting {
            return;
        }
        crate::win_integration::flush_pending_tray_tooltip();
        if crate::win_integration::is_force_quit_requested() {
            self.force_exit(el);
            return;
        }
        if crate::win_integration::take_pending_show_main_window() {
            self.restore_root_window();
        }
        let now = Instant::now();
        let due: Vec<ViewportId> = self
            .pending_repaints
            .iter()
            .filter_map(|(&id, &when)| if when <= now { Some(id) } else { None })
            .collect();
        for id in due {
            self.pending_repaints.remove(&id);
            if let Some(vp) = self.viewports.get(&id) {
                vp.window.request_redraw();
            }
        }

        if let Some(earliest) = self.pending_repaints.values().copied().min() {
            el.set_control_flow(ControlFlow::WaitUntil(earliest));
        } else {
            el.set_control_flow(ControlFlow::Wait);
        }
    }
}

pub fn run_native_software<F>(root_builder: ViewportBuilder, app_factory: F) -> Result<(), String>
where
    F: FnOnce(&Context) -> FrfNativeApp,
{
    let event_loop: EventLoop<UserEvent> = EventLoop::with_user_event()
        .build()
        .map_err(|e| format!("EventLoop build failed: {e}"))?;

    let softbuffer_context = softbuffer::Context::new(event_loop.owned_display_handle())
        .map_err(|e| format!("softbuffer context failed: {e}"))?;

    let egui_ctx = Context::default();
    let proxy = event_loop.create_proxy();
    egui_ctx.set_request_repaint_callback(move |info| {
        let _ = proxy.send_event(UserEvent::RequestRepaint {
            viewport_id: info.viewport_id,
            when: Instant::now() + info.delay,
            cumulative_pass_nr: info.current_cumulative_pass_nr,
        });
    });

    let wake_proxy = event_loop.create_proxy();
    crate::win_integration::register_host_wake(move |ev| {
        let _ = wake_proxy.send_event(UserEvent::HostWake(ev));
    });

    let mut host = SwHost::new(egui_ctx, softbuffer_context, root_builder, app_factory);
    let res = event_loop
        .run_app(&mut host)
        .map_err(|e| format!("EventLoop error: {e}"));
    crate::win_integration::clear_tray_icon();
    res
}

pub fn render_snapshot_png<F>(path: &str, tab: Option<&str>, app_factory: F) -> Result<(), String>
where
    F: FnOnce(&Context) -> FrfNativeApp,
{
    let egui_ctx = Context::default();
    let mut app = app_factory(&egui_ctx);
    if let Some(t) = tab {
        app.select_tab_str(t);
    }
    let mut renderer = EguiSoftwareRender::new(ColorFieldOrder::Rgba);

    // Allow async Quick Picks & initial covers to settle briefly.
    std::thread::sleep(std::time::Duration::from_millis(1800));

    let w = 1280usize;
    let h = 800usize;
    let mut buffer = vec![[0u8; 4]; w * h];

    for frame in 0..5 {
        if frame == 1 {
            std::thread::sleep(std::time::Duration::from_millis(800));
        } else if frame == 2 {
            std::thread::sleep(std::time::Duration::from_millis(1200));
        } else if frame == 3 {
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(w as f32, h as f32),
            )),
            time: Some(frame as f64 * 0.05),
            ..Default::default()
        };
        let out = egui_ctx.run_ui(raw, |ui| app.update(ui));
        let clipped = egui_ctx.tessellate(out.shapes, out.pixels_per_point);
        buffer.fill([0, 0, 0, 255]);
        let mut buf_ref = BufferMutRef::new(&mut buffer, w, h);
        renderer.render(&mut buf_ref, &clipped, &out.textures_delta, out.pixels_per_point);
    }

    let flat: Vec<u8> = buffer.into_iter().flatten().collect();
    image::save_buffer(path, &flat, w as u32, h as u32, image::ColorType::Rgba8)
        .map_err(|e| format!("save_buffer failed: {e}"))
}
