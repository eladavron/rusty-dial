#[path = "src/icon_art.rs"]
#[allow(dead_code)]
mod icon_art;

use std::path::PathBuf;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="RustyDial" version="1.0.0.0"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>
"#;

/// Side length of the rasterised GitHub mark; keep in sync with `GITHUB_MARK_PX` in `src/ui.rs`.
const GITHUB_MARK_PX: u32 = 48;

/// Rasterises the GitHub mark (Primer Octicons, MIT) into an alpha mask for the settings header.
fn render_github_mark(out_dir: &std::path::Path) {
    use resvg::{tiny_skia, usvg};
    let svg =
        std::fs::read_to_string("assets/github-mark.svg").expect("read assets/github-mark.svg");
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default())
        .expect("parse GitHub mark SVG");
    let mut pixmap = tiny_skia::Pixmap::new(GITHUB_MARK_PX, GITHUB_MARK_PX).unwrap();
    let scale = GITHUB_MARK_PX as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let alpha: Vec<u8> = pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| px[3])
        .collect();
    std::fs::write(out_dir.join("github-mark.alpha"), alpha).expect("write GitHub mark");
}

fn main() {
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/github-mark.svg");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    render_github_mark(&out_dir);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let ico = icon_art::encode_ico(
        &[16, 20, 24, 32, 40, 48, 64, 256],
        icon_art::ACCENT_CONNECTED,
    );
    let ico_path = out_dir.join("rusty-dial.ico");
    std::fs::write(&ico_path, &ico).expect("write icon");

    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().unwrap())
        .set("ProductName", "Rusty Dial")
        .set(
            "FileDescription",
            "Rusty Dial - MX Creative Dialpad remapper",
        )
        .set("LegalCopyright", "MIT OR Apache-2.0")
        .set("OriginalFilename", "rusty-dial.exe")
        .set("ProductVersion", &version)
        .set("FileVersion", &version)
        .set_manifest(MANIFEST);
    res.compile().expect("compile Windows resources");
}
