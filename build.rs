use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let icon_path = out.join("pasteflow.ico");
    fs::write(&icon_path, make_icon()).expect("write generated application icon");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon(icon_path.to_string_lossy().as_ref());
        resource.set("ProductName", "PasteFlow");
        resource.set("FileDescription", "Fast native Windows clipboard manager");
        let manifest_version = format!(
            "{}.0",
            env::var("CARGO_PKG_VERSION").expect("package version")
        );
        let manifest = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{manifest_version}" processorArchitecture="*" name="PasteFlow" type="win32"/>
  <description>Fast native Windows clipboard manager</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
</assembly>"#,
        );
        resource.set_manifest(&manifest);
        resource
            .compile()
            .expect("compile Windows application resources");
    }
}

fn make_icon() -> Vec<u8> {
    const SIZE: usize = 256;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let inside_card = rounded_rect(px, py, 18.0, 18.0, 238.0, 238.0, 48.0);
            let i = (y * SIZE + x) * 4;
            if inside_card {
                let t = (x + y) as f32 / (2 * SIZE) as f32;
                pixels[i] = (28.0 + 24.0 * t) as u8;
                pixels[i + 1] = (91.0 + 34.0 * t) as u8;
                pixels[i + 2] = (230.0 - 8.0 * t) as u8;
                pixels[i + 3] = 255;
            }
        }
    }

    // White clipboard body, blue clip, and three blue text strokes.
    paint_round_rect(
        &mut pixels,
        64.0,
        58.0,
        178.0,
        213.0,
        18.0,
        [248, 250, 252, 255],
    );
    paint_round_rect(
        &mut pixels,
        91.0,
        43.0,
        151.0,
        79.0,
        12.0,
        [11, 55, 145, 255],
    );
    paint_round_rect(
        &mut pixels,
        105.0,
        50.0,
        137.0,
        66.0,
        8.0,
        [248, 250, 252, 255],
    );
    for &(y, x2) in &[(111.0, 153.0), (136.0, 153.0), (161.0, 140.0)] {
        paint_round_rect(&mut pixels, 87.0, y, x2, y + 10.0, 5.0, [63, 112, 226, 255]);
    }

    let mut dib = Vec::with_capacity(40 + pixels.len() + SIZE * SIZE / 8);
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(SIZE as i32).to_le_bytes());
    dib.extend_from_slice(&((SIZE * 2) as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
    for _ in 0..4 {
        dib.extend_from_slice(&0i32.to_le_bytes());
    }
    for y in (0..SIZE).rev() {
        for x in 0..SIZE {
            let i = (y * SIZE + x) * 4;
            dib.extend_from_slice(&[pixels[i + 2], pixels[i + 1], pixels[i], pixels[i + 3]]);
        }
    }
    dib.resize(dib.len() + SIZE * SIZE / 8, 0);

    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.push(0);
    ico.push(0);
    ico.push(0);
    ico.push(0);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(dib.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&dib);
    ico
}

fn rounded_rect(px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32, r: f32) -> bool {
    let cx = px.clamp(x1 + r, x2 - r);
    let cy = py.clamp(y1 + r, y2 - r);
    (px - cx).powi(2) + (py - cy).powi(2) <= r * r && px >= x1 && px <= x2 && py >= y1 && py <= y2
}

fn paint_round_rect(pixels: &mut [u8], x1: f32, y1: f32, x2: f32, y2: f32, r: f32, color: [u8; 4]) {
    for y in y1 as usize..y2 as usize {
        for x in x1 as usize..x2 as usize {
            if rounded_rect(x as f32 + 0.5, y as f32 + 0.5, x1, y1, x2, y2, r) {
                let i = (y * 256 + x) * 4;
                pixels[i..i + 4].copy_from_slice(&color);
            }
        }
    }
}
