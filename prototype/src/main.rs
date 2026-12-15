//! kroma-proto                 open the window
//! kroma-proto --bench [WxH…]  time the develop kernel headless (default 1920x1080 3000x2000 6000x4000)
//! kroma-proto --dump out.png [WxH] [exposure=1 highlights=-1 …]  render one frame to PNG

use kroma_proto::pipeline::DevelopParams;

fn parse_size(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--bench") => {
            let mut sizes: Vec<_> = args[1..].iter().filter_map(|a| parse_size(a)).collect();
            if sizes.is_empty() {
                sizes = vec![(1920, 1080), (3000, 2000), (6000, 4000)];
            }
            let iters = std::env::var("KROMA_ITERS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(30);
            kroma_proto::bench::run(&sizes, iters)
        }
        Some("--dump") => {
            let path = args.get(1).ok_or("--dump needs an output path")?;
            let mut size = (1500, 1000);
            let mut p = DevelopParams::default();
            for a in &args[2..] {
                if let Some(s) = parse_size(a) {
                    size = s;
                    continue;
                }
                let (k, v) = a
                    .split_once('=')
                    .ok_or_else(|| format!("bad argument {a}"))?;
                let v: f32 = v.parse()?;
                match k {
                    "exposure" => p.exposure_ev = v,
                    "temperature" => p.temperature = v,
                    "tint" => p.tint = v,
                    "contrast" => p.contrast = v,
                    "highlights" => p.highlights = v,
                    "shadows" => p.shadows = v,
                    "saturation" => p.saturation = v,
                    _ => return Err(format!("unknown parameter {k}").into()),
                }
            }
            kroma_proto::bench::dump(path, size.0, size.1, p)
        }
        _ => Ok(kroma_proto::run()?),
    }
}
