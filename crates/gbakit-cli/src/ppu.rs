//! CLI subcommand for GBA Hardware PPU X-Ray layer splitting (`gbakit ppu split`).

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use gbakit::gfx::{split_ppu_layers, RawPngEncoder};
use serde_json::json;

#[derive(Subcommand, Debug)]
pub enum PpuCommands {
    /// Split GBA VRAM (96 KiB), PRAM (1 KiB), OAM (1 KiB), and optional I/O (1 KiB) into RGBA layer PNGs
    Split {
        /// Path to 96 KiB GBA VRAM dump
        #[arg(long = "vram")]
        vram: PathBuf,
        /// Path to 1 KiB GBA Palette RAM (PRAM) dump
        #[arg(long = "pram")]
        pram: PathBuf,
        /// Path to 1 KiB GBA OAM dump
        #[arg(long = "oam")]
        oam: PathBuf,
        /// Optional path to GBA LCD I/O register dump (DISPCNT, BG0CNT..BG3CNT, BG0HOFS..BG3VOFS)
        #[arg(long = "io")]
        io: Option<PathBuf>,
        /// Output directory for composite.png, bg0.png..bg3.png, and obj.png
        #[arg(short = 'o', long = "output", alias = "out-dir")]
        output: PathBuf,
        /// Overwrite existing PNG files
        #[arg(long = "force")]
        force: bool,
    },
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8], force: bool) -> Result<(), String> {
    if path.exists() && !force {
        return Err(format!(
            "refusing to overwrite existing file {} without --force",
            path.display()
        ));
    }
    let bytes = RawPngEncoder::encode_rgba8(width, height, rgba)
        .map_err(|e| format!("encode PNG {}: {e}", path.display()))?;
    fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
}

pub fn dispatch_ppu(cmd: PpuCommands, as_json: bool) -> Result<(), String> {
    match cmd {
        PpuCommands::Split {
            vram,
            pram,
            oam,
            io,
            output,
            force,
        } => {
            let vram_bytes =
                fs::read(&vram).map_err(|e| format!("read {}: {e}", vram.display()))?;
            let pram_bytes =
                fs::read(&pram).map_err(|e| format!("read {}: {e}", pram.display()))?;
            let oam_bytes =
                fs::read(&oam).map_err(|e| format!("read {}: {e}", oam.display()))?;
            let io_bytes = match &io {
                Some(p) => Some(fs::read(p).map_err(|e| format!("read {}: {e}", p.display()))?),
                None => None,
            };

            let layers = split_ppu_layers(&vram_bytes, &pram_bytes, &oam_bytes, io_bytes.as_deref())
                .map_err(|e| format!("ppu split: {e}"))?;

            fs::create_dir_all(&output)
                .map_err(|e| format!("create dir {}: {e}", output.display()))?;

            let composite_path = output.join("composite.png");
            let bg0_path = output.join("bg0.png");
            let bg1_path = output.join("bg1.png");
            let bg2_path = output.join("bg2.png");
            let bg3_path = output.join("bg3.png");
            let obj_path = output.join("obj.png");

            write_png(&composite_path, layers.width, layers.height, &layers.composite, force)?;
            write_png(&bg0_path, layers.width, layers.height, &layers.bg0, force)?;
            write_png(&bg1_path, layers.width, layers.height, &layers.bg1, force)?;
            write_png(&bg2_path, layers.width, layers.height, &layers.bg2, force)?;
            write_png(&bg3_path, layers.width, layers.height, &layers.bg3, force)?;
            write_png(&obj_path, layers.width, layers.height, &layers.obj, force)?;

            let composite_str = composite_path.display().to_string();
            let bg0_str = bg0_path.display().to_string();
            let bg1_str = bg1_path.display().to_string();
            let bg2_str = bg2_path.display().to_string();
            let bg3_str = bg3_path.display().to_string();
            let obj_str = obj_path.display().to_string();

            if as_json {
                let payload = json!({
                    "width": layers.width,
                    "height": layers.height,
                    "mode": layers.mode.as_u8(),
                    "mode_name": layers.mode.as_str(),
                    "forced_blank": layers.forced_blank,
                    "obj_1d_mapping": layers.obj_1d_mapping,
                    "bg0_enabled": layers.bg0_enabled,
                    "bg1_enabled": layers.bg1_enabled,
                    "bg2_enabled": layers.bg2_enabled,
                    "bg3_enabled": layers.bg3_enabled,
                    "obj_enabled": layers.obj_enabled,
                    "sprite_count": layers.sprite_count,
                    "outputs": {
                        "composite": composite_str,
                        "bg0": bg0_str,
                        "bg1": bg1_str,
                        "bg2": bg2_str,
                        "bg3": bg3_str,
                        "obj": obj_str,
                    }
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "PPU split: {}x{} (mode {} - {})",
                    layers.width,
                    layers.height,
                    layers.mode.as_u8(),
                    layers.mode.as_str()
                );
                println!(
                    "Layers: bg0={} bg1={} bg2={} bg3={} obj={} ({} sprites)",
                    if layers.bg0_enabled { "on" } else { "off" },
                    if layers.bg1_enabled { "on" } else { "off" },
                    if layers.bg2_enabled { "on" } else { "off" },
                    if layers.bg3_enabled { "on" } else { "off" },
                    if layers.obj_enabled { "on" } else { "off" },
                    layers.sprite_count
                );
                println!("Outputs:");
                println!("  composite: {composite_str}");
                println!("  bg0:       {bg0_str}");
                println!("  bg1:       {bg1_str}");
                println!("  bg2:       {bg2_str}");
                println!("  bg3:       {bg3_str}");
                println!("  obj:       {obj_str}");
            }
            Ok(())
        }
    }
}
