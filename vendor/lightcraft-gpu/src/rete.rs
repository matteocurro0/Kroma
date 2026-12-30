//! Kroma's own: convolutional networks on the GPU, for any size of picture. A [`Rete`] is a list of
//! layers, each a convolution that can add another layer's result to what it reads or to what it
//! gives; that is all the networks Kroma uses need. It runs on the device of the denoise kernels
//! ([`crate::nn`]), apart from the one that draws, in submissions short enough for every driver.

use crate::nn::{self, Dev};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::sync::Mutex;
use wgpu::util::DeviceExt;

/// How a layer's result is as large as what it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misura {
    /// The same.
    Pari,
    /// Half: a 2 × 2 kernel every two pixels.
    Meta,
    /// Twice: the transpose of the above.
    Doppia,
}

/// One layer. Tensors go by number: 0 is the picture, `i + 1` what layer `i` gives.
#[derive(Clone, Debug)]
pub struct Strato {
    pub da: usize,
    /// Added to `da` before.
    pub piu: Option<usize>,
    /// Added to the result.
    pub somma: Option<usize>,
    pub misura: Misura,
    /// Side of the kernel: 1 or 3 with [`Misura::Pari`], else 2.
    pub lato: usize,
    pub entrano: usize,
    pub escono: usize,
    /// `[escono][entrano][lato][lato]`; with [`Misura::Doppia`], `[entrano][escono][2][2]`.
    pub pesi: Vec<f32>,
    /// One for each channel given, or none.
    pub scarti: Vec<f32>,
    /// The slope below zero of each channel given: none, the result is as it is; one, the same for all.
    pub pendenze: Vec<f32>,
}

/// A network: what the picture has, and the layers in order.
#[derive(Clone, Debug, Default)]
pub struct Rete {
    pub canali: usize,
    pub strati: Vec<Strato>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Parametri {
    h: u32,
    w: u32,
    cin: u32,
    n: u32,
    npad: u32,
    k: u32,
    modo: u32,
    cout: u32,
    piu: u32,
    somma: u32,
    da: u32,
    zero: u32,
}

/// Rows and columns of a block of the product.
const BLOCCO: usize = 64;

struct Chiamata {
    bk: u32,
    gruppi: [u32; 2],
    legame: wgpu::BindGroup,
    lavoro: u64,
}

/// A network ready to run on pictures of one size.
pub struct Esecutore {
    dev: &'static Dev,
    pipeline: HashMap<u32, wgpu::ComputePipeline>,
    chiamate: Vec<Chiamata>,
    ingresso: wgpu::Buffer,
    uscita: wgpu::Buffer,
    lettura: wgpu::Buffer,
    entrano: usize,
    escono: usize,
    quattro: (usize, usize),
    pixel: (usize, usize),
    una: Mutex<()>,
}

fn quattro(n: usize) -> usize {
    n.next_multiple_of(4)
}

impl Esecutore {
    /// Gets `rete` ready for pictures of `w` × `h`.
    pub fn nuovo(rete: &Rete, w: usize, h: usize) -> Result<Self, String> {
        let dev = nn::dev()?;
        let d = &dev.device;
        // The size and channels of each tensor.
        let mut forme = vec![(w, h, rete.canali)];
        for (i, s) in rete.strati.iter().enumerate() {
            let forma = |t: usize| forme.get(t).copied().filter(|_| t <= i).ok_or("a layer reads what is not there yet");
            let (w, h, c) = forma(s.da)?;
            let fuori = match s.misura {
                Misura::Pari => (w, h),
                Misura::Meta if w.is_multiple_of(2) && h.is_multiple_of(2) => (w / 2, h / 2),
                Misura::Meta => return Err("the picture's size does not halve".into()),
                Misura::Doppia => (w * 2, h * 2),
            };
            let nucleo = s.lato * s.lato * s.entrano * s.escono;
            let giusto = c == s.entrano
                && s.piu.map_or(Ok(true), |t| forma(t).map(|f| f == (w, h, c)))?
                && s.somma.map_or(Ok(true), |t| forma(t).map(|f| f == (fuori.0, fuori.1, s.escono)))?
                && !(s.piu.is_some() && s.somma.is_some())
                && match s.misura {
                    Misura::Pari => s.lato == 1 || s.lato == 3,
                    _ => s.lato == 2,
                }
                && s.pesi.len() == nucleo
                && (s.scarti.is_empty() || s.scarti.len() == s.escono)
                && (s.pendenze.len() <= 1 || s.pendenze.len() == s.escono)
                // (its columns are four times the channels given, which must be whole fours)
                && (s.misura != Misura::Doppia || s.escono.is_multiple_of(4));
            if !giusto {
                return Err(format!("layer {i} does not fit"));
            }
            forme.push((fuori.0, fuori.1, s.escono));
        }
        let ultimo = rete.strati.len();
        let (ow, oh, escono) = *forme.last().ok_or("no layers")?;
        let grande = |f: (usize, usize, usize)| (f.0 * f.1 * quattro(f.2) * 4) as u64;
        if ultimo == 0 || forme.iter().any(|f| grande(*f) > dev.limits.max_storage_buffer_binding_size.min(2 << 30)) {
            return Err("the picture is too large for this GPU".into());
        }

        let mut serve = vec![0usize; forme.len()];
        for (i, s) in rete.strati.iter().enumerate() {
            for t in [Some(s.da), s.piu, s.somma].into_iter().flatten() {
                serve[t] = i;
            }
        }
        let spazio = |f, altro| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("kroma.rete"),
                size: grande(f),
                usage: wgpu::BufferUsages::STORAGE | altro,
                mapped_at_creation: false,
            })
        };
        let ingresso = spazio(forme[0], wgpu::BufferUsages::COPY_DST);
        let uscita = spazio(forme[ultimo], wgpu::BufferUsages::COPY_SRC);
        // Where each tensor is; a buffer nobody reads any more is used again.
        let mut posti: Vec<wgpu::Buffer> = vec![ingresso.clone()];
        let mut liberi: Vec<wgpu::Buffer> = Vec::new();

        let voce = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let legge = wgpu::BufferBindingType::Storage { read_only: true };
        let disposizione = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kroma.rete"),
            entries: &[
                voce(0, wgpu::BufferBindingType::Uniform),
                voce(1, legge),
                voce(2, legge),
                voce(3, legge),
                voce(4, legge),
                voce(5, wgpu::BufferBindingType::Storage { read_only: false }),
            ],
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kroma.rete"),
            bind_group_layouts: &[Some(&disposizione)],
            immediate_size: 0,
        });
        let mut pipeline = HashMap::new();
        let mut chiamate = Vec::new();
        for (i, s) in rete.strati.iter().enumerate() {
            let (sw, sh, _) = forme[s.da];
            let (fw, fh, _) = forme[i + 1];
            let doppia = s.misura == Misura::Doppia;
            let (cin, cout) = (quattro(s.entrano), quattro(s.escono));
            let (rw, rh) = if doppia { (sw, sh) } else { (fw, fh) };
            let colonne = if doppia { 4 * cout } else { cout };
            let npad = colonne.next_multiple_of(BLOCCO);
            let k = s.lato * s.lato;
            let taps = if doppia { 1 } else { k };
            let mut pesi = vec![0f32; taps * cin * npad];
            for co in 0..s.escono {
                for ci in 0..s.entrano {
                    for t in 0..k {
                        if doppia {
                            pesi[ci * npad + t * cout + co] = s.pesi[(ci * s.escono + co) * k + t];
                        } else {
                            pesi[(t * cin + ci) * npad + co] = s.pesi[(co * s.entrano + ci) * k + t];
                        }
                    }
                }
            }
            let canale = |c: usize| if doppia { c % cout } else { c };
            let scarti = (0..npad).map(|c| s.scarti.get(canale(c)).copied().unwrap_or(0.0));
            let pendenze = (0..npad).map(|c| match s.pendenze.as_slice() {
                [] => 1.0,
                [una] => *una,
                v => v.get(canale(c)).copied().unwrap_or(1.0),
            });
            let scarti: Vec<f32> = scarti.chain(pendenze).collect();
            let fisso = |dati: &[f32]| {
                d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("kroma.rete.pesi"),
                    contents: bytemuck::cast_slice(dati),
                    usage: wgpu::BufferUsages::STORAGE,
                })
            };
            let (pesi, scarti) = (fisso(&pesi), fisso(&scarti));
            let dst = if i + 1 == ultimo {
                uscita.clone()
            } else {
                let g = grande(forme[i + 1]);
                match liberi.iter().position(|b| b.size() == g) {
                    Some(p) => liberi.swap_remove(p),
                    None => spazio(forme[i + 1], wgpu::BufferUsages::empty()),
                }
            };
            let altro = s.piu.or(s.somma).unwrap_or(s.da);
            let bk: u32 = if cin.is_multiple_of(16) { 16 } else { 4 };
            pipeline.entry(bk).or_insert_with(|| {
                let m = d.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("kroma.rete"),
                    source: wgpu::ShaderSource::Wgsl(sorgente(bk).into()),
                });
                d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("kroma.rete"),
                    layout: Some(&pl),
                    module: &m,
                    entry_point: Some("main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                })
            });
            for (da, quanti, lavoro) in nn::conv_pieces(rw * rh, BLOCCO as u32, npad, taps * cin, nn::WORK_PER_SUBMIT) {
                let p = Parametri {
                    h: rh as u32,
                    w: rw as u32,
                    cin: cin as u32,
                    n: colonne as u32,
                    npad: npad as u32,
                    k: s.lato as u32,
                    modo: match s.misura {
                        Misura::Pari => 0,
                        Misura::Meta => 1,
                        Misura::Doppia => 2,
                    },
                    cout: cout as u32,
                    piu: u32::from(s.piu.is_some()),
                    somma: u32::from(s.somma.is_some()),
                    da,
                    zero: 0,
                };
                let u = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("kroma.rete.parametri"),
                    contents: bytemuck::bytes_of(&p),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let b = [&u, &posti[s.da], &posti[altro], &pesi, &scarti, &dst];
                let voci: Vec<wgpu::BindGroupEntry<'_>> = b
                    .iter()
                    .enumerate()
                    .map(|(i, b)| wgpu::BindGroupEntry {
                        binding: i as u32,
                        resource: b.as_entire_binding(),
                    })
                    .collect();
                chiamate.push(Chiamata {
                    bk,
                    gruppi: [quanti, (npad / BLOCCO) as u32],
                    legame: d.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("kroma.rete"),
                        layout: &disposizione,
                        entries: &voci,
                    }),
                    lavoro,
                });
            }
            posti.push(dst);
            for t in 1..=i {
                if serve[t] == i && [Some(s.da), s.piu, s.somma].contains(&Some(t)) {
                    liberi.push(posti[t].clone());
                }
            }
        }
        let lettura = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("kroma.rete.lettura"),
            size: uscita.size(),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Ok(Self {
            dev,
            pipeline,
            chiamate,
            ingresso,
            uscita,
            lettura,
            entrano: rete.canali,
            escono,
            quattro: (quattro(rete.canali), quattro(escono)),
            pixel: (w * h, ow * oh),
            una: Mutex::new(()),
        })
    }

    /// Runs it on `immagine`, one channel after the other, and gives the result the same way.
    pub fn esegui(&self, immagine: &[f32]) -> Result<Vec<f32>, String> {
        let _una = self.una.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _lavoro = crate::exit::enter().ok_or(nn::CLOSING)?;
        let d = self.dev;
        if let Some(e) = nn::broken_reason() {
            return Err(e);
        }
        if immagine.len() != self.pixel.0 * self.entrano {
            return Err("a picture of another size".into());
        }
        let mut dentro = vec![0f32; self.pixel.0 * self.quattro.0];
        for (c, piano) in immagine.chunks_exact(self.pixel.0).enumerate() {
            for (o, v) in dentro.iter_mut().skip(c).step_by(self.quattro.0).zip(piano) {
                *o = *v;
            }
        }
        let ambiti = [
            d.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
            d.device.push_error_scope(wgpu::ErrorFilter::Validation),
            d.device.push_error_scope(wgpu::ErrorFilter::Internal),
        ];
        d.queue.write_buffer(&self.ingresso, 0, bytemuck::cast_slice(&dentro));
        let lavori: Vec<u64> = self.chiamate.iter().map(|c| c.lavoro).collect();
        for tratto in nn::submissions(&lavori, nn::WORK_PER_SUBMIT) {
            let mut e = d.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut p = e.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                for c in &self.chiamate[tratto] {
                    p.set_pipeline(&self.pipeline[&c.bk]);
                    p.set_bind_group(0, &c.legame, &[]);
                    p.dispatch_workgroups(c.gruppi[0], c.gruppi[1], 1);
                }
            }
            d.queue.submit([e.finish()]);
        }
        let mut e = d.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        e.copy_buffer_to_buffer(&self.uscita, 0, &self.lettura, 0, self.uscita.size());
        d.queue.submit([e.finish()]);
        let vista = self.lettura.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        vista.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let atteso = d.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(ATTESA),
        });
        let [memoria, regole, interno] = ambiti;
        let errori = [pollster::block_on(interno.pop()), pollster::block_on(regole.pop()), pollster::block_on(memoria.pop())];
        let [interno, regole, memoria] = errori;
        if let Some(e) = memoria {
            return Err(format!("the GPU ran out of memory: {e}"));
        }
        if let Some(e) = interno.or(regole) {
            nn::mark_broken(&format!("device error: {e}"));
            return Err(e.to_string());
        }
        if let Err(e) = atteso {
            nn::mark_broken(&format!("the GPU did not finish: {e}"));
            return Err(e.to_string());
        }
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let mut fuori = vec![0f32; self.pixel.1 * self.escono];
        {
            let dati = vista.get_mapped_range().map_err(|e| format!("{e:?}"))?;
            let dati: &[[u8; 4]] = dati.as_chunks::<4>().0;
            for (c, piano) in fuori.chunks_exact_mut(self.pixel.1).enumerate() {
                for (o, v) in piano.iter_mut().zip(dati.iter().skip(c).step_by(self.quattro.1)) {
                    *o = f32::from_le_bytes(*v);
                }
            }
        }
        self.lettura.unmap();
        Ok(fuori)
    }
}

/// The GPU that takes longer than this for one picture is given up on.
const ATTESA: std::time::Duration = std::time::Duration::from_secs(120);

fn sorgente(bk: u32) -> String {
    include_str!("wgsl/rete.wgsl").replace("{{BK}}", &bk.to_string())
}

/// The same on the processor, plainly: what the GPU is checked against.
#[doc(hidden)]
pub fn sul_processore(rete: &Rete, w: usize, h: usize, immagine: &[f32]) -> Vec<f32> {
    let mut v = vec![(w, h, immagine.to_vec())];
    for s in &rete.strati {
        let (w, h, a) = &v[s.da];
        let mut a = a.clone();
        if let Some(t) = s.piu {
            a.iter_mut().zip(&v[t].2).for_each(|(a, b)| *a += b);
        }
        let (w, h) = (*w, *h);
        let (fw, fh) = match s.misura {
            Misura::Pari => (w, h),
            Misura::Meta => (w / 2, h / 2),
            Misura::Doppia => (w * 2, h * 2),
        };
        let mut o = vec![0f32; fw * fh * s.escono];
        let k = s.lato;
        for co in 0..s.escono {
            for y in 0..fh {
                for x in 0..fw {
                    let mut t = s.scarti.get(co).copied().unwrap_or(0.0);
                    for ci in 0..s.entrano {
                        if s.misura == Misura::Doppia {
                            t += a[ci * w * h + (y / 2) * w + x / 2] * s.pesi[(ci * s.escono + co) * 4 + (y % 2) * 2 + x % 2];
                            continue;
                        }
                        for ky in 0..k {
                            for kx in 0..k {
                                let (sy, sx) = if s.misura == Misura::Meta {
                                    (Some(2 * y + ky), Some(2 * x + kx))
                                } else {
                                    ((y + ky).checked_sub(k / 2), (x + kx).checked_sub(k / 2))
                                };
                                if let (Some(sy), Some(sx)) = (sy.filter(|v| *v < h), sx.filter(|v| *v < w)) {
                                    t += a[ci * w * h + sy * w + sx] * s.pesi[((co * s.entrano + ci) * k + ky) * k + kx];
                                }
                            }
                        }
                    }
                    let pend = match s.pendenze.as_slice() {
                        [] => 1.0,
                        [una] => *una,
                        v => v[co],
                    };
                    o[co * fw * fh + y * fw + x] = if t < 0.0 { t * pend } else { t };
                }
            }
        }
        if let Some(t) = s.somma {
            o.iter_mut().zip(&v[t].2).for_each(|(a, b)| *a += b);
        }
        v.push((fw, fh, o));
    }
    v.pop().map(|v| v.2).unwrap_or_default()
}
