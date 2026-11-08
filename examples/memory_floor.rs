//! Diagnostic: a blank window using exactly the player's Slint backend and release profile.
//! No audio device, directory scan, text, models, or timers that redraw the window.
use slint::ComponentHandle;
slint::slint! {
    export component EmptyWindow inherits Window {
        title: "Didi2 · backend memory baseline";
        width: 900px;
        height: 500px;
        background: #f1f1f1;
    }
}
fn main() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()?;
    let window = EmptyWindow::new()?;
    slint::Timer::single_shot(std::time::Duration::from_secs(30), || {
        slint::quit_event_loop().ok();
    });
    window.run()
}
