use eframe::egui::{self, Color32};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

struct HeadFetchResult {
    query_key: String,
    image: Option<egui::ColorImage>,
}

pub struct SkinPreview {
    steve_head_tex: Option<egui::TextureHandle>,
    custom_head_tex: Option<egui::TextureHandle>,
    last_head_query: String,
    pending_head_query: Option<(String, Instant)>,
    head_rx: Option<Receiver<HeadFetchResult>>,
}

impl SkinPreview {
    pub fn new(use_ely_by: bool, username: &str) -> Self {
        let initial_query = if use_ely_by {
            username.trim().to_string()
        } else {
            String::new()
        };

        let pending_head_query = if !initial_query.is_empty() {
            Some((initial_query.clone(), Instant::now() - Duration::from_secs(1)))
        } else {
            None
        };

        Self {
            steve_head_tex: None,
            custom_head_tex: None,
            last_head_query: initial_query,
            pending_head_query,
            head_rx: None,
        }
    }

    pub fn update(&mut self, ctx: &egui::Context, use_ely_by: bool, username: &str) {
        if self.steve_head_tex.is_none() {
            self.steve_head_tex = Some(ctx.load_texture(
                "steve_head",
                create_steve_head_image(),
                egui::TextureOptions::NEAREST,
            ));
        }

        if let Some(rx) = &self.head_rx {
            if let Ok(res) = rx.try_recv() {
                self.head_rx = None;
                let current_key = if use_ely_by { username.trim() } else { "" };
                if res.query_key.eq_ignore_ascii_case(current_key) {
                    self.custom_head_tex = res.image.map(|img| {
                        ctx.load_texture("ely_head", img, egui::TextureOptions::NEAREST)
                    });
                }
            }
        }

        let desired_key = if use_ely_by {
            username.trim().to_string()
        } else {
            String::new()
        };

        if !desired_key.eq_ignore_ascii_case(&self.last_head_query) {
            self.last_head_query = desired_key.clone();
            if desired_key.is_empty() {
                self.custom_head_tex = None;
                self.pending_head_query = None;
            } else {
                self.pending_head_query = Some((desired_key, Instant::now()));
            }
        }

        if let Some((query, changed_at)) = &self.pending_head_query {
            let elapsed = changed_at.elapsed();
            if elapsed >= Duration::from_millis(450) {
                let q = query.clone();
                self.pending_head_query = None;
                let (tx, rx) = mpsc::channel::<HeadFetchResult>();
                let ctx_clone = ctx.clone();
                std::thread::spawn(move || {
                    let image = fetch_ely_head_image(&q);
                    let _ = tx.send(HeadFetchResult {
                        query_key: q,
                        image,
                    });
                    ctx_clone.request_repaint();
                });
                self.head_rx = Some(rx);
            } else {
                ctx.request_repaint_after(Duration::from_millis(450) - elapsed);
            }
        }
    }

    pub fn current_texture(&self, use_ely_by: bool) -> Option<&egui::TextureHandle> {
        if use_ely_by {
            self.custom_head_tex
                .as_ref()
                .or(self.steve_head_tex.as_ref())
        } else {
            self.steve_head_tex.as_ref()
        }
    }

    pub fn is_custom_loaded(&self, use_ely_by: bool) -> bool {
        use_ely_by && self.custom_head_tex.is_some()
    }
}

fn create_steve_head_image() -> egui::ColorImage {
    let skin = Color32::from_rgb(183, 130, 100);
    let hair = Color32::from_rgb(47, 32, 19);
    let eye_w = Color32::from_rgb(255, 255, 255);
    let eye_b = Color32::from_rgb(65, 55, 135);
    let nose = Color32::from_rgb(148, 96, 72);
    let mouth = Color32::from_rgb(112, 66, 52);

    let pixels = [
        hair, hair, hair, hair, hair, hair, hair, hair,
        hair, hair, hair, hair, hair, hair, hair, hair,
        hair, skin, skin, skin, skin, skin, skin, hair,
        skin, skin, skin, skin, skin, skin, skin, skin,
        skin, eye_w, eye_b, skin, skin, eye_b, eye_w, skin,
        skin, skin, skin, nose, nose, skin, skin, skin,
        skin, skin, mouth, skin, skin, mouth, skin, skin,
        skin, skin, mouth, mouth, mouth, mouth, skin, skin,
    ];
    egui::ColorImage {
        size: [8, 8],
        pixels: pixels.to_vec(),
    }
}

fn fetch_ely_head_image(username: &str) -> Option<egui::ColorImage> {
    let url = format!("https://skinsystem.ely.by/skins/{}.png", username.trim());
    let rt = tokio::runtime::Runtime::new().ok()?;
    let bytes = rt.block_on(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .build()
            .ok()?;
        let resp = client.get(&url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.bytes().await.ok()
    })?;

    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    if img.width() < 64 || img.height() < 32 {
        return None;
    }

    let mut out = Vec::with_capacity(64);
    for y in 0..8u32 {
        for x in 0..8u32 {
            let base = img.get_pixel(8 + x, 8 + y).0;
            let hat = img.get_pixel(40 + x, 8 + y).0;
            let a = hat[3] as u32;
            let inv = 255 - a;
            let r = ((hat[0] as u32 * a + base[0] as u32 * inv) / 255) as u8;
            let g = ((hat[1] as u32 * a + base[1] as u32 * inv) / 255) as u8;
            let b = ((hat[2] as u32 * a + base[2] as u32 * inv) / 255) as u8;
            out.push(Color32::from_rgba_unmultiplied(r, g, b, 255));
        }
    }

    Some(egui::ColorImage {
        size: [8, 8],
        pixels: out,
    })
}
