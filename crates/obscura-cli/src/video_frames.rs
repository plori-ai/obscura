use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Args;
use obscura_js::frame_stats::StageClock;
use obscura_browser::{BrowserContext, FrameStage, FrameStats, Page, RenderOptions, RenderSession};

#[derive(Args)]
#[command(
    about = "Experimental local page capture. Writes tightly packed premultiplied RGBA8 to stdout."
)]
pub struct VideoArgs {
    page: PathBuf,
    #[arg(long, default_value_t = 600, help = "Hard process deadline in seconds")]
    timeout: u64,
    #[arg(long, default_value_t = 1920)]
    width: u32,
    #[arg(long, default_value_t = 1080)]
    height: u32,
    #[arg(long, help = "Compare each frame with a fresh repaint")]
    oracle: bool,
    #[arg(long, help = "Print mean exclusive stage times to stderr")]
    stats: bool,
    #[arg(
        long,
        value_delimiter = ',',
        help = "Capture these absolute frame indices in order"
    )]
    frames: Vec<u64>,
    #[arg(long, help = "Load additional system fonts from this directory")]
    font_dir: Vec<PathBuf>,
}

pub async fn run(args: VideoArgs) -> Result<()> {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(args.timeout));
        eprintln!("video capture exceeded the {} s deadline", args.timeout);
        std::process::exit(124);
    });
    super::configure_font_directories(&args.font_dir)?;
    let url = url::Url::from_file_path(args.page.canonicalize()?)
        .ok()
        .context("invalid local file path")?;
    let mut context = BrowserContext::new("video".into());
    context.set_allow_file_access(true);
    let mut page = Page::new("video".into(), Arc::new(context));
    page.set_viewport((args.width as f32, args.height as f32));
    page.set_network_offline(true);
    page.navigate(url.as_str()).await?;
    let mut session = RenderSession::new(
        page,
        RenderOptions {
            measure: args.stats,
            verify_repaint: args.oracle,
        },
    )
    .await?;
    let frames: Box<dyn Iterator<Item = u64>> = if args.frames.is_empty() {
        Box::new(0..session.frame_count())
    } else {
        Box::new(args.frames.into_iter())
    };
    let mut output = io::stdout().lock();
    let start = Instant::now();
    let mut totals = FrameStats::default();
    let mut count = 0;
    for index in frames {
        let mut frame = session.frame(index).await?;
        if let Some(report) = frame.oracle {
            eprintln!("frame {index} paint damage {report}");
            anyhow::ensure!(report.recorded_missed == 0, "recorded damage missed changed pixels on frame {index}");
        }
        let writing = args.stats.then(StageClock::now);
        output
            .write_all(frame.premultiplied_rgba())
            .and_then(|()| output.flush())
            .with_context(|| {
                format!("write frame {index} at {} s", index as f64 / session.fps())
            })?;
        if let (Some(stats), Some(writing)) = (&mut frame.stats, writing) {
            stats.record_since(FrameStage::Write, &writing);
            totals.accumulate(stats);
        }
        count += 1;
    }
    if args.stats {
        eprintln!(
            "frames {count}\nloop ms/frame {:.4}",
            start.elapsed().as_secs_f64() * 1000.0 / count as f64
        );
        if totals.recording.frames > 0 { eprintln!("paint damage totals {}", totals.recording); }
        eprint!("{}", totals.layer_totals());
        eprint!("{}", totals.mean_frame_times(count));
    }
    Ok(())
}
