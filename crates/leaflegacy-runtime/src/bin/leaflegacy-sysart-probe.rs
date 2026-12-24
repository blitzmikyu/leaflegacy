//! System-art inventory probe: decodes every sys####.bmp member of
//! GRP.PAK to a PNG plus a geometry/member manifest, so native-screen
//! implementation lanes can identify the retail save/load/config/menu
//! chrome visually without reverse-engineering the archive by hand.
//! Read-only on the game directory; writes only into --out-dir.

use clap::Parser;
use leaflegacy_runtime::LeafResources;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
}

#[derive(Debug, Serialize)]
struct MemberRow {
    member: String,
    width: u32,
    height: u32,
    bits_per_pixel: u16,
    position: Option<(u32, u32)>,
    backing_size: Option<(u32, u32)>,
    alpha_plane: bool,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    std::fs::create_dir_all(&args.out_dir)?;
    let mut resources = LeafResources::open_selected(&args.game_dir, &["GRP.PAK"])?;
    let names: Vec<String> = {
        let Some(archive) = resources.archive("GRP.PAK") else {
            anyhow::bail!("GRP.PAK not open");
        };
        archive
            .archive()
            .entries
            .iter()
            .map(|entry| entry.name.clone())
            .filter(|name| name.to_ascii_lowercase().starts_with("sys"))
            .collect()
    };
    let mut rows = Vec::new();
    for name in names {
        let image = match leaflegacy_runtime::read_image(&mut resources, "GRP.PAK", &name) {
            Ok(image) => image,
            Err(error) => {
                eprintln!("skip {name}: {error}");
                continue;
            }
        };
        rows.push(MemberRow {
            member: name.clone(),
            width: image.image.width,
            height: image.image.height,
            bits_per_pixel: image.image.bits_per_pixel,
            position: image.image.position,
            backing_size: image.image.backing_size,
            alpha_plane: image.image.alpha_plane,
        });
        let frame = leaflegacy_runtime::FrameBuffer {
            width: image.image.width,
            height: image.image.height,
            rgba: image.image.rgba.clone(),
        };
        let stem = name.trim_end_matches(".bmp").trim_end_matches(".BMP");
        frame.write_png(&args.out_dir.join(format!("{stem}.png")))?;
    }
    rows.sort_by(|a, b| a.member.cmp(&b.member));
    std::fs::write(
        args.out_dir.join("sysart-manifest.json"),
        serde_json::to_string_pretty(&rows)?,
    )?;
    println!("decoded {} sys members", rows.len());
    Ok(())
}
