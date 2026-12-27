#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! PolyStrata launcher: start a model, watch it, talk to it, connect an IDE to it.

mod api;

use eframe::egui::{self, vec2, Color32, CornerRadius, FontFamily, FontId, RichText, Sense, Stroke};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// one graphite ramp, three text roles, one accent
const BG: Color32 = Color32::from_rgb(0x14, 0x15, 0x17);
const SURFACE: Color32 = Color32::from_rgb(0x1b, 0x1d, 0x20);
const RAISED: Color32 = Color32::from_rgb(0x24, 0x27, 0x2b);
const LINE: Color32 = Color32::from_rgb(0x2e, 0x31, 0x36);
const TEXT: Color32 = Color32::from_rgb(0xe7, 0xe8, 0xea);
const SECOND: Color32 = Color32::from_rgb(0xae, 0xb2, 0xb9);
const MUTED: Color32 = Color32::from_rgb(0x82, 0x87, 0x90);
const ACCENT: Color32 = Color32::from_rgb(0x10, 0xb9, 0x81);
const ON_ACCENT: Color32 = Color32::from_rgb(0x04, 0x1f, 0x15);
const BAD: Color32 = Color32::from_rgb(0xe0, 0x7a, 0x6e);
const HISTORY: usize = 120;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Models,
    Monitor,
    Chat,
    Connect,
    Settings,
}

#[derive(Default)]
struct Live {
    up: bool,
    metrics: Value,
    status: Value,
    speed: VecDeque<f32>,
    read: Span,
    write: Span,
    seen: HashSet<String>,
}

/// Lowest, average and highest speed over the requests seen since the launcher opened.
#[derive(Default)]
struct Span {
    min: f64,
    max: f64,
    sum: f64,
    n: u32,
}

impl Span {
    fn add(&mut self, v: f64) {
        self.min = if self.n == 0 { v } else { self.min.min(v) };
        self.max = self.max.max(v);
        self.sum += v;
        self.n += 1;
    }

    fn text(&self) -> String {
        if self.n == 0 {
            return "мін —   сер —   макс —".into();
        }
        format!("мін {:.0}   сер {:.0}   макс {:.0}", self.min, self.sum / self.n as f64, self.max)
    }
}

// shorter requests measure the start-up delay, not the speed
const MIN_READ: f64 = 256.0;
const MIN_WRITE: f64 = 16.0;

fn read_rate(request: &Value) -> Option<f64> {
    let (tokens, ms) = request["prompt_read"].as_f64().zip(request["prompt_ms"].as_f64())?;
    (ms > 0.0).then(|| tokens / ms * 1000.0)
}

impl Live {
    fn record(&mut self, requests: &Value) {
        for r in requests.as_array().into_iter().flatten() {
            let Some(id) = r["id"].as_str() else { continue };
            if !self.seen.insert(id.into()) {
                continue;
            }
            if let Some(v) = read_rate(r).filter(|_| r["prompt_read"].as_f64() >= Some(MIN_READ)) {
                self.read.add(v);
            }
            if let Some(v) = r["decode_tok_s"].as_f64().filter(|_| r["output_tokens"].as_f64() >= Some(MIN_WRITE)) {
                self.write.add(v);
            }
        }
    }
}

struct Message {
    user: bool,
    text: String,
    thinking: String,
    sources: Vec<(String, String)>,
}

#[derive(Default)]
struct Chat {
    messages: Vec<Message>,
    busy: bool,
    note: String,
}

struct App {
    root: Option<PathBuf>,
    models: Vec<api::Model>,
    selected: usize,
    server: Option<api::Server>,
    started: Instant,
    error: String,
    tab: Tab,
    live: Arc<Mutex<Live>>,
    port: Arc<AtomicU16>,
    chat: Arc<Mutex<Chat>>,
    cancel: Arc<AtomicBool>,
    input: String,
    think: bool,
    search: bool,
    check: String,
    key: String,
    key_note: Arc<Mutex<String>>,
    shot: Option<String>,
}

fn poll(ctx: egui::Context, live: Arc<Mutex<Live>>, port: Arc<AtomicU16>) {
    loop {
        let port = port.load(Ordering::Relaxed);
        let status = api::get(port, "/status");
        let metrics = api::get(port, "/metrics").map(|mut m| {
            api::normalize(&mut m, status.as_ref().unwrap_or(&Value::Null));
            m
        });
        let changed = {
            let mut live = live.lock().unwrap();
            let was_up = live.up;
            live.up = metrics.is_some();
            if let Some(m) = &metrics {
                live.record(&m["requests"]);
            }
            let metrics = metrics.unwrap_or(Value::Null);
            let status = status.unwrap_or(Value::Null);
            if live.up {
                let details = &status["bottleneck"]["details"];
                let speed = metrics["live"]["tok_s"].as_f64().or(details["tok_s"].as_f64()).unwrap_or(0.0);
                live.speed.push_back(speed as f32);
                if live.speed.len() > HISTORY {
                    live.speed.pop_front();
                }
            }
            let changed = was_up != live.up || live.metrics != metrics || live.status != status;
            live.metrics = metrics;
            live.status = status;
            changed
        };
        if changed {
            ctx.request_repaint();
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, file, family) in [
        ("ui", r"C:\Windows\Fonts\segoeui.ttf", FontFamily::Proportional),
        ("mono", r"C:\Windows\Fonts\consola.ttf", FontFamily::Monospace),
    ] {
        if let Ok(bytes) = std::fs::read(file) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.entry(family).or_default().insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [
            (Small, FontId::proportional(12.0)),
            (Body, FontId::proportional(14.0)),
            (Button, FontId::proportional(14.0)),
            (Heading, FontId::proportional(20.0)),
            (Monospace, FontId::monospace(13.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.extreme_bg_color = SURFACE;
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0_f32, TEXT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
        for (w, fill) in [
            (&mut v.widgets.noninteractive, SURFACE),
            (&mut v.widgets.inactive, RAISED),
            (&mut v.widgets.hovered, LINE),
            (&mut v.widgets.active, LINE),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.fg_stroke.color = TEXT;
            w.corner_radius = CornerRadius::same(4); // 8 turns checkboxes into circles
        }
    });
}

fn card() -> egui::Frame {
    egui::Frame::new().fill(SURFACE).stroke(Stroke::new(1.0_f32, LINE)).corner_radius(12).inner_margin(16)
}

fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(ON_ACCENT)).fill(ACCENT)
}

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(MUTED).size(12.0)
}

fn number(value: Option<f64>, unit: &str) -> String {
    value.map(|v| format!("{v:.0}{unit}")).unwrap_or_else(|| "—".into())
}

/// One load figure: a percentage, its bar and what is behind it.
fn gauge(ui: &mut egui::Ui, label: &str, percent: Option<f64>, detail: String) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(muted(label));
        ui.label(RichText::new(number(percent, "%")).size(24.0));
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
        ui.painter().rect_filled(bar, 2.0, RAISED);
        let share = (percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32;
        ui.painter().rect_filled(egui::Rect::from_min_size(bar.min, vec2(bar.width() * share, 4.0)), 2.0, ACCENT);
        ui.add(egui::Label::new(muted(detail)).truncate());
    });
}

fn speed_card(ui: &mut egui::Ui, label: &str, now: Option<f64>, span: &Span) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(muted(label));
        ui.horizontal(|ui| {
            ui.label(RichText::new(number(now, "")).size(32.0));
            ui.label(muted("ток/с зараз"));
        });
        ui.label(RichText::new(span.text()).monospace().color(SECOND));
    });
}

/// The signature: what the model is doing right now.
fn phase_strip(ui: &mut egui::Ui, live: &Live) {
    let busy = live.status["busy"].as_bool().unwrap_or(false);
    let phase = live.status["phase"].as_str().unwrap_or("");
    let active = if !busy {
        None
    } else if phase.contains("read") || phase.contains("prompt") || phase.contains("prefill") {
        Some(0)
    } else if phase.contains("think") || phase.contains("reason") {
        Some(1)
    } else {
        Some(2)
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let width = (rect.width() - 16.0) / 3.0;
    for (i, label) in ["Читає", "Думає", "Пише"].into_iter().enumerate() {
        let left = rect.left() + i as f32 * (width + 8.0);
        let on = active == Some(i);
        let bar = egui::Rect::from_min_size(egui::pos2(left, rect.top()), vec2(width, 4.0));
        ui.painter().rect_filled(bar, 2.0, if on { ACCENT } else { RAISED });
        ui.painter().text(
            egui::pos2(left, rect.top() + 8.0),
            egui::Align2::LEFT_TOP,
            label,
            FontId::proportional(12.0),
            if on { TEXT } else { MUTED },
        );
    }
}

fn chart(ui: &mut egui::Ui, values: &VecDeque<f32>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 160.0), Sense::hover());
    let top = values.iter().copied().fold(20.0_f32, f32::max) * 1.15;
    for share in [0.0, 0.5, 1.0] {
        let y = rect.bottom() - share * rect.height() / 1.15;
        ui.painter().hline(rect.x_range(), y, Stroke::new(1.0_f32, LINE));
        ui.painter().text(egui::pos2(rect.right(), y - 2.0), egui::Align2::RIGHT_BOTTOM, format!("{:.0}", share * top / 1.15), FontId::monospace(11.0), MUTED);
    }
    let step = rect.width() / (HISTORY - 1) as f32;
    let offset = HISTORY - values.len();
    let points: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(i, v)| egui::pos2(rect.left() + (offset + i) as f32 * step, rect.bottom() - v / top * rect.height()))
        .collect();
    if points.len() > 1 {
        ui.painter().add(egui::Shape::line(points, Stroke::new(2.0_f32, ACCENT)));
    }
}

fn copy_block(ui: &mut egui::Ui, title: &str, note: &str, text: &str) {
    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Копіювати").clicked() {
                    ui.ctx().copy_text(text.to_string());
                }
            });
        });
        ui.label(muted(note));
        egui::Frame::new().fill(BG).corner_radius(8).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).monospace().color(SECOND));
        });
    });
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        style(&cc.egui_ctx);
        let root = api::repo_root();
        let models = root.as_deref().map(api::models).unwrap_or_default();
        let live = Arc::new(Mutex::new(Live::default()));
        let port = Arc::new(AtomicU16::new(models.first().map_or(8080, |m| m.port)));
        let (ctx, live_copy, port_copy) = (cc.egui_ctx.clone(), live.clone(), port.clone());
        std::thread::spawn(move || poll(ctx, live_copy, port_copy));
        let tab = match std::env::var("POLYSTRATA_TAB").as_deref() {
            Ok("monitor") => Tab::Monitor,
            Ok("chat") => Tab::Chat,
            Ok("connect") => Tab::Connect,
            Ok("settings") => Tab::Settings,
            _ => Tab::Models,
        };
        Self {
            root,
            models,
            selected: 0,
            server: None,
            started: Instant::now(),
            error: String::new(),
            tab,
            live,
            port,
            chat: Default::default(),
            cancel: Default::default(),
            input: String::new(),
            think: false,
            search: false,
            check: String::new(),
            key: api::load_key(),
            key_note: Default::default(),
            shot: std::env::var("POLYSTRATA_SHOT").ok(),
        }
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Пошук TinyFish").size(16.0));
            ui.label(muted("Вставте свій API-ключ. Він зберігається в %APPDATA%\\PolyStrata\\launcher.json на цьому ПК і не потрапляє в репозиторій."));
            ui.hyperlink_to("Отримати ключ на agent.tinyfish.ai/api-keys", "https://agent.tinyfish.ai/api-keys");
            ui.add(egui::TextEdit::singleline(&mut self.key).password(true).hint_text("API-ключ").desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                if ui.add(primary("Зберегти й перевірити")).clicked() {
                    self.key = self.key.trim().to_string();
                    let saved = api::save_key(&self.key);
                    let (key, note, ctx) = (self.key.clone(), self.key_note.clone(), ui.ctx().clone());
                    *note.lock().unwrap() = match &saved {
                        Ok(()) if key.is_empty() => "Ключ прибрано: пошук піде через DuckDuckGo та Bing.".into(),
                        Ok(()) => "Збережено, перевіряю…".into(),
                        Err(e) => format!("Не вдалося зберегти: {e}"),
                    };
                    if saved.is_ok() && !key.is_empty() {
                        std::thread::spawn(move || {
                            let text = match api::tinyfish_search(&key, "TinyFish") {
                                Ok(found) => format!("Ключ працює, результатів: {}.", found.len()),
                                Err(e) => e,
                            };
                            *note.lock().unwrap() = text;
                            ctx.request_repaint();
                        });
                    }
                }
                ui.label(RichText::new(self.key_note.lock().unwrap().as_str()).color(SECOND));
            });
        });
    }

    fn models_tab(&mut self, ui: &mut egui::Ui, up: bool) {
        let Some(root) = self.root.clone() else {
            ui.label("Не знайшов PolyStrata: тримайте exe всередині теки репозиторію (local/launcher/target/release).");
            return;
        };
        if self.models.is_empty() {
            ui.label("У terminal/ немає конфігів strata-*.json. Створіть: python local/local.py config <конфіг від setup>");
        }
        let running = self.server.is_some() || up;
        for i in 0..self.models.len() {
            let model = self.models[i].clone();
            let mine = self.selected == i && self.server.is_some();
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&model.name).size(16.0));
                        ui.label(muted(format!("контекст {}K · порт {}", model.context / 1024, model.port)));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if mine {
                            if ui.button("Зупинити").clicked() {
                                self.server = None;
                            }
                            ui.label(RichText::new(if up { "Працює" } else { "Завантажується" }).color(if up { ACCENT } else { SECOND }));
                        } else if ui.add_enabled(!running, primary("Запустити")).clicked() {
                            self.selected = i;
                            self.port.store(model.port, Ordering::Relaxed);
                            self.error.clear();
                            self.started = Instant::now();
                            match api::start(&root, &model) {
                                Ok(server) => self.server = Some(server),
                                Err(e) => self.error = format!("Не вдалося запустити: {e}"),
                            }
                        }
                    });
                });
            });
        }
        if up && self.server.is_none() {
            ui.horizontal(|ui| {
                ui.label(muted("Сервер уже запущений не з лончера: закриття вікна його не зупинить."));
                if ui.button("Зупинити його").clicked() {
                    self.error = api::stop_external(self.port.load(Ordering::Relaxed)).err().unwrap_or_default();
                }
            });
        } else if self.server.is_some() && !up {
            ui.label(muted(format!("Перший запуск триває хвилину-дві. Минуло {} с.", self.started.elapsed().as_secs())));
        }
        if !self.error.is_empty() {
            ui.label(RichText::new(&self.error).color(BAD).monospace());
        }
        ui.label(muted("Коли вікно лончера закрити, запущена ним модель і рушій зупиняться."));
    }

    fn monitor_tab(&self, ui: &mut egui::Ui, live: &Live) {
        if !live.up {
            ui.label("Сервер не відповідає. Запустіть модель на вкладці «Моделі».");
            return;
        }
        let m = &live.metrics;
        let (now, hw, engine) = (&m["live"], &m["hardware"], &m["engine"]);
        let state = now["state"].as_str().unwrap_or("");
        let count = |v: &Value| number(v.as_f64(), "");
        ui.label(RichText::new(match state {
            "reading" if now["prompt_read"].is_null() => format!("Читає запит: {} токенів, {}", count(&now["prompt_total"]), number(now["elapsed_s"].as_f64(), " с")),
            "reading" => format!("Читає запит: {} з {} токенів, {}", count(&now["prompt_read"]), count(&now["prompt_total"]), number(now["elapsed_s"].as_f64(), " с")),
            "generating" => format!("Пише відповідь: {} з {} токенів, {}", count(&now["generated"]), count(&now["max_tokens"]), number(now["elapsed_s"].as_f64(), " с")),
            _ => "Вільна, чекає на запит".into(),
        }).color(SECOND));
        ui.columns(2, |c| {
            speed_card(&mut c[0], "Письмо", now["tok_s"].as_f64(), &live.write);
            speed_card(&mut c[1], "Читання", now["prefill_tok_s_mean"].as_f64().filter(|_| state == "reading"), &live.read);
        });
        ui.label(muted(format!("Мін, сер і макс: за запитами з часу відкриття лончера, читання від {MIN_READ:.0} нових токенів, відповіді від {MIN_WRITE:.0}.")));

        let gb = |v: &Value| v.as_f64().map(|b| b / 1_073_741_824.0);
        let share = |used: &str, total: &str| hw[used].as_f64().zip(hw[total].as_f64()).filter(|(_, t)| *t > 0.0).map(|(u, t)| u / t * 100.0);
        let of = |used: &str, total: &str| gb(&hw[used]).zip(gb(&hw[total])).map(|(u, t)| format!("{u:.1} з {t:.1} ГБ")).unwrap_or_else(|| "—".into());
        ui.columns(4, |c| {
            gauge(&mut c[0], "Процесор", hw["cpu"].as_f64(), format!("{} потоків", count(&m["hardware_static"]["threads"])));
            gauge(&mut c[1], "Відеокарта", hw["gpu_util"].as_f64(), format!("{}, {}", number(hw["gpu_temp"].as_f64(), " °C"), number(hw["gpu_power"].as_f64(), " Вт")));
            gauge(&mut c[2], "Оперативна пам'ять", share("ram_used", "ram_total"), of("ram_used", "ram_total"));
            gauge(&mut c[3], "Відеопам'ять", share("gpu_mem_used", "gpu_mem_total"), of("gpu_mem_used", "gpu_mem_total"));
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(muted("Письмо, ток/с за останні 2 хвилини"));
            chart(ui, &live.speed);
        });

        let totals = &m["totals"];
        let last = &m["requests"][0];
        let percent = |part: Option<f64>, whole: Option<f64>| number(part.zip(whole).filter(|(_, w)| *w > 0.0).map(|(p, w)| p / w * 100.0), "%");
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label("Рушій");
            egui::Grid::new("engine").num_columns(4).spacing(vec2(24.0, 4.0)).show(ui, |ui| {
                for (i, (label, value)) in [
                    ("Запитів", count(&totals["requests"])),
                    ("Токенів на вхід", count(&totals["prompt_tokens"])),
                    ("Токенів у відповідях", count(&totals["output_tokens"])),
                    ("Взято з кешу", percent(totals["reused"].as_f64(), totals["prompt_tokens"].as_f64())),
                    ("Влучання кешу експертів", number(last["hit_rate"].as_f64().map(|h| h * 100.0), "%")),
                    ("Прийнято чернеток", percent(totals["drafts_accepted"].as_f64(), totals["drafts_offered"].as_f64())),
                    ("Експертів у VRAM", count(&engine["expert_slots"])),
                    ("Читання з диска", number(hw["disk_read_mb"].as_f64(), " МБ/с")),
                    ("PCIe на карту", number(hw["gpu_pcie_rx_mb"].as_f64(), " МБ/с")),
                    ("Контекст", number(engine["max_context"].as_f64().map(|c| c / 1024.0), "K")),
                ].into_iter().enumerate() {
                    ui.label(muted(label));
                    ui.label(RichText::new(value).monospace());
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
            let severity = m["bottleneck"]["severity"].as_str().unwrap_or("ok");
            if let Some(summary) = m["bottleneck"]["summary"].as_str().filter(|_| severity != "ok") {
                ui.label(RichText::new(summary).color(SECOND));
            }
        });

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label("Останні запити");
            egui::Grid::new("requests").num_columns(6).spacing(vec2(24.0, 4.0)).show(ui, |ui| {
                for head in ["Вхід", "З кешу", "Відповідь", "Письмо, ток/с", "Читання, ток/с", "Перший токен"] {
                    ui.label(muted(head));
                }
                ui.end_row();
                for r in m["requests"].as_array().into_iter().flatten().take(8) {
                    for cell in [
                        count(&r["prompt_tokens"]),
                        count(&r["reused"]),
                        count(&r["output_tokens"]),
                        count(&r["decode_tok_s"]),
                        number(read_rate(r), ""),
                        r["first_engine_token_s"].as_f64().map(|s| format!("{s:.1} с")).unwrap_or_else(|| "—".into()),
                    ] {
                        ui.label(RichText::new(cell).monospace());
                    }
                    ui.end_row();
                }
            });
        });
    }

    fn send(&mut self, ctx: &egui::Context) {
        let question = self.input.trim().to_string();
        let mut chat = self.chat.lock().unwrap();
        if question.is_empty() || chat.busy {
            return;
        }
        self.input.clear();
        let history: Vec<Value> = chat
            .messages
            .iter()
            .map(|m| json!({"role": if m.user { "user" } else { "assistant" }, "content": m.text}))
            .collect();
        chat.messages.push(Message { user: true, text: question.clone(), thinking: String::new(), sources: vec![] });
        chat.messages.push(Message { user: false, text: String::new(), thinking: String::new(), sources: vec![] });
        chat.busy = true;
        chat.note = if self.search { "Шукаю в інтернеті…".into() } else { String::new() };
        drop(chat);
        self.cancel.store(false, Ordering::Relaxed);
        let (ctx, state, cancel) = (ctx.clone(), self.chat.clone(), self.cancel.clone());
        let (port, think, search, key) = (self.port.load(Ordering::Relaxed), self.think, self.search, self.key.clone());
        std::thread::spawn(move || {
            let mut messages = history;
            let mut content = question.clone();
            if search {
                let mut warning = String::new();
                match api::research(&key, &question) {
                    Ok((context, found, note)) => {
                        warning = note;
                        content = format!("{context}\nQuestion: {question}");
                        if let Some(answer) = state.lock().unwrap().messages.last_mut() {
                            answer.sources = found.into_iter().map(|f| (f.title, f.url)).collect();
                        }
                    }
                    Err(e) => content = format!("{question}\n\n(The web search failed: {e}. Say that you could not search.)"),
                }
                state.lock().unwrap().note = warning;
                ctx.request_repaint();
            }
            messages.push(json!({"role": "user", "content": content}));
            let result = if cancel.load(Ordering::Relaxed) {
                Ok(())
            } else {
                api::chat(port, &messages, think, |text, thinking| {
                    if let Some(answer) = state.lock().unwrap().messages.last_mut() {
                        if thinking { &mut answer.thinking } else { &mut answer.text }.push_str(text);
                    }
                    ctx.request_repaint();
                    !cancel.load(Ordering::Relaxed)
                })
            };
            let mut chat = state.lock().unwrap();
            chat.busy = false;
            if let Err(e) = result {
                chat.note = format!("Помилка: {e}");
            }
            drop(chat);
            ctx.request_repaint();
        });
    }

    fn chat_tab(&mut self, ui: &mut egui::Ui, up: bool) {
        let mut send = false;
        egui::TopBottomPanel::bottom("composer").frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 8))).show_inside(ui, |ui| {
            let busy = self.chat.lock().unwrap().busy;
            let box_ = ui.add(
                egui::TextEdit::multiline(&mut self.input)
                    .hint_text("Запитання. Enter надсилає, Shift+Enter робить новий рядок")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)),
            );
            send = box_.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.search, "Шукати в інтернеті");
                ui.checkbox(&mut self.think, "Думати довше");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if busy {
                        if ui.button("Зупинити").clicked() {
                            self.cancel.store(true, Ordering::Relaxed);
                        }
                    } else {
                        send |= ui.add_enabled(up, primary("Надіслати")).clicked();
                        if ui.button("Очистити").clicked() {
                            self.chat.lock().unwrap().messages.clear();
                        }
                    }
                });
            });
        });
        if send && up {
            self.send(ui.ctx());
        }
        egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
            let chat = self.chat.lock().unwrap();
            if chat.messages.is_empty() {
                ui.label(muted("Коротке запитання до локальної моделі. З пошуком запит іде в TinyFish (ключ у «Налаштуваннях») або в DuckDuckGo чи Bing."));
            }
            for message in &chat.messages {
                let fill = if message.user { RAISED } else { SURFACE };
                egui::Frame::new().fill(fill).corner_radius(12).inner_margin(12).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if !message.thinking.is_empty() {
                        egui::CollapsingHeader::new(muted("Міркування")).id_salt(message as *const Message).show(ui, |ui| {
                            ui.label(RichText::new(&message.thinking).color(MUTED));
                        });
                    }
                    ui.label(&message.text);
                    for (i, (title, url)) in message.sources.iter().enumerate() {
                        ui.hyperlink_to(format!("[{}] {title}", i + 1), url);
                    }
                });
            }
            if !chat.note.is_empty() {
                ui.label(muted(chat.note.clone()));
            }
        });
    }

    fn connect_tab(&mut self, ui: &mut egui::Ui, up: bool) {
        let Some(model) = self.models.get(self.selected).cloned() else {
            ui.label("Немає жодної моделі.");
            return;
        };
        let base = api::base_url(model.port);
        let (id, context) = (&model.id, model.context);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Перевірити з'єднання").clicked() {
                    self.check = match api::get(model.port, "/v1/models") {
                        Some(v) => format!("Сервер відповідає, модель: {}", v["data"][0]["id"].as_str().unwrap_or("?")),
                        None => "Сервер не відповідає. Спочатку запустіть модель.".into(),
                    };
                }
                ui.label(RichText::new(&self.check).color(if up { SECOND } else { BAD }));
            });
            copy_block(ui, "Будь-яка програма з OpenAI API", "Ключ потрібен лише формально: підійде будь-який рядок.",
                &format!("Base URL: {base}/v1\nAPI key:  local\nModel:    {id}\nContext:  {context}"));
            copy_block(ui, "Kilo Code", "Додайте в ~/.config/kilo/kilo.jsonc, у розділ \"provider\".",
                &format!("\"strata\": {{\n  \"name\": \"Strata (local)\",\n  \"npm\": \"@ai-sdk/openai-compatible\",\n  \"options\": {{ \"baseURL\": \"{base}/v1\", \"apiKey\": \"local\" }},\n  \"models\": {{\n    \"{id}\": {{\n      \"name\": \"{}\",\n      \"reasoning\": true,\n      \"tool_call\": true,\n      \"limit\": {{ \"context\": {context}, \"output\": 8192 }}\n    }}\n  }}\n}}", model.name));
            copy_block(ui, "Claude Code у терміналі", "PowerShell. Діє лише в цьому вікні; хмарні моделі в інших вікнах не зачіпає.",
                &format!("$env:ANTHROPIC_BASE_URL = \"{base}\"\n$env:ANTHROPIC_AUTH_TOKEN = \"local\"\n$env:ANTHROPIC_MODEL = \"claude-sonnet-4-6\"\nclaude"));
            copy_block(ui, "Claude Desktop", "Увага: поки цей режим увімкнено, хмарні моделі Anthropic у застосунку недоступні.",
                &format!("1. Help > Troubleshooting > Enable Developer Mode\n2. Developer > Configure Third-Party Inference\n3. Provider: Gateway\n4. Gateway base URL: {base}   (без /v1)\n5. Credential: статичний ключ local, схема bearer\n6. Модель: claude-sonnet-4-6 (PolyStrata назву не враховує)"));
        });
    }
}

fn save_ppm(path: &str, image: &egui::ColorImage) {
    let mut out = format!("P6\n{} {}\n255\n", image.width(), image.height()).into_bytes();
    out.extend(image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]));
    let _ = std::fs::write(path, out);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some(status) = self.server.as_mut().and_then(|s| s.child.try_wait().ok().flatten()) {
            let log = self.root.as_deref().and_then(|r| std::fs::read_to_string(api::server_log(r)).ok()).unwrap_or_default();
            let mut tail: Vec<&str> = log.lines().rev().take(6).collect();
            tail.reverse();
            self.error = format!("Сервер завершився ({status}):\n{}", tail.join("\n"));
            self.server = None;
        }
        if self.server.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if let Some(path) = self.shot.clone() {
            let image = ctx.input(|i| i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            }));
            if let Some(image) = image {
                save_ppm(&path, &image);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if self.started.elapsed() > Duration::from_secs(3) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        let live = self.live.clone();
        let up = live.lock().unwrap().up;
        let margin = egui::Frame::new().fill(BG).inner_margin(egui::Margin::symmetric(24, 12));
        egui::TopBottomPanel::top("header").frame(margin).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("PolyStrata").size(20.0));
                ui.add_space(16.0);
                for (tab, label) in [(Tab::Models, "Моделі"), (Tab::Monitor, "Монітор"), (Tab::Chat, "Чат"), (Tab::Connect, "Підключення"), (Tab::Settings, "Налаштування")] {
                    ui.selectable_value(&mut self.tab, tab, label);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let name = self.models.get(self.selected).map(|m| m.name.as_str()).unwrap_or("");
                    ui.label(muted(if up { name } else { "модель не запущена" }));
                });
            });
            phase_strip(ui, &live.lock().unwrap());
        });
        egui::CentralPanel::default().frame(margin).show(ctx, |ui| match self.tab {
            Tab::Models => self.models_tab(ui, up),
            Tab::Monitor => {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.monitor_tab(ui, &live.lock().unwrap()));
            }
            Tab::Chat => self.chat_tab(ui, up),
            Tab::Connect => self.connect_tab(ui, up),
            Tab::Settings => self.settings_tab(ui),
        });
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.server = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_are_tracked_once_per_request() {
        let mut live = Live::default();
        let requests = json!([
            {"id": "a", "prompt_read": 1000, "prompt_ms": 500.0, "output_tokens": 100, "decode_tok_s": 80.0},
            {"id": "b", "prompt_read": 20, "prompt_ms": 500.0, "output_tokens": 100, "decode_tok_s": 60.0},
        ]);
        live.record(&requests);
        live.record(&requests);
        assert_eq!((live.read.n, live.read.max), (1, 2000.0));
        assert_eq!(live.write.text(), "мін 60   сер 70   макс 80");
    }
}

fn main() -> eframe::Result {
    if !api::single_instance() {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([960.0, 680.0]).with_min_inner_size([720.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native("PolyStrata", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
