//! Renders Frogurt's five states to PNGs: the stand-ins the app shows on a machine with no GPU.
//!
//!     cargo run -p polaris-frog --release --example sprites -- polaris-app/assets/frog
//!
//! Needs a GPU of its own (the one the app would use); writes `<state>.png`, 512 px square, with
//! transparency.

use polaris_frog::{Animator, Frame, Renderer, State};

#[tokio::main]
async fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "frog-sprites".into()));
    std::fs::create_dir_all(&out).expect("create the output folder");
    let instance = wgpu::Instance::default();
    let adapter = instance.request_adapter(&wgpu::RequestAdapterOptions::default()).await.expect("a GPU adapter");
    let (device, queue) = adapter.request_device(&wgpu::DeviceDescriptor::default()).await.expect("a device");
    let mut renderer = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm);
    for state in State::ALL {
        let mut frog = Animator::new(state);
        frog.hold();
        let draws = frog.draws(1.1, polaris_frog::shapes(), true);
        renderer.render(&device, &queue, 1, Frame { size: (512, 512), draws: &draws });
        let (w, h, px) = renderer.read(&device, &queue, 1).expect("the picture");
        let path = out.join(format!("{}.png", state.id()));
        image::save_buffer(&path, &px, w, h, image::ColorType::Rgba8).expect("write the png");
        println!("{}", path.display());
    }
}
