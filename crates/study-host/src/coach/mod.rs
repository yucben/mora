//! Offline reads never start a worker. The browser requests each eligible
//! segment explicitly. Concurrent calls share work for the complete thought.
mod lesson;
mod worker;

use crate::router::{AppContext, HttpResponse};
use lesson::Question;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};
use study_core::{
    context::SentenceContext,
    cues::DeepCoach,
    model::{ClipId, Segment},
};

#[derive(Clone, Serialize, Deserialize)]
struct Settings {
    #[serde(skip_serializing, default)]
    enabled: bool,
    #[serde(skip_serializing, default)]
    api_key: String,
    language: String,
    endpoint: String,
    model: String,
}

impl Settings {
    fn contains_key(&self, text: &str) -> bool {
        !self.api_key.is_empty() && text.contains(&self.api_key)
    }

    fn valid(&self) -> bool {
        matches!(self.language.as_str(), "zh" | "en")
            && (worker::valid_endpoint(&self.endpoint)
                || (!self.enabled && self.endpoint.is_empty()))
            && (!self.enabled || !self.model.trim().is_empty())
            && self.model.len() <= 256
            && self.api_key.len() <= 4096
            && self
                .api_key
                .bytes()
                .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\\'))
            && !self.contains_key(&self.model)
            && !self.contains_key(&self.endpoint)
    }
}

fn save(path: &Path, data: &impl Serialize) -> Result<(), ()> {
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::options()
        .create_new(true)
        .write(true)
        .open(&temp)
        .map_err(|_| ())?;
    let result = serde_json::to_writer(&mut file, data).is_ok() && file.flush().is_ok();
    drop(file);
    if result && fs::rename(&temp, path).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(&temp);
    Err(())
}

type Flight = Arc<OnceLock<Result<(), ()>>>;

pub struct Coach {
    path: PathBuf,
    settings: Mutex<Settings>,
    running: Mutex<HashMap<String, Flight>>,
}

impl Coach {
    pub fn new(root: &Path) -> Self {
        let path = root.join(".coach.json");
        let mut settings: Settings = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_else(|| Settings {
                language: "zh".into(),
                model: String::new(),
                endpoint: String::new(),
                enabled: false,
                api_key: String::new(),
            });
        // Even a hand-edited configuration cannot grant network permission.
        settings.enabled = false;
        settings.api_key.clear();
        Self {
            path,
            settings: Mutex::new(settings),
            running: Mutex::default(),
        }
    }

    pub fn settings(&self, update: Option<&[u8]>) -> HttpResponse {
        let mut current = self.settings.lock().unwrap();
        if let Some(body) = update {
            let Ok(mut next) = serde_json::from_slice::<Settings>(body) else {
                return HttpResponse::error(400, "Invalid coach settings");
            };
            if !next.enabled {
                next.api_key.clear();
            } else if next.endpoint == current.endpoint && next.api_key.is_empty() {
                next.api_key.clone_from(&current.api_key);
            }
            if !next.valid() {
                return HttpResponse::error(400, "Invalid coach settings");
            }
            if fs::create_dir_all(self.path.parent().unwrap()).is_err()
                || save(&self.path, &next).is_err()
            {
                return HttpResponse::error(500, "Cannot save coach settings");
            }
            *current = next;
        }
        let mut response = json!(*current);
        response["enabled"] = json!(current.enabled);
        response["has_key"] = json!(!current.api_key.is_empty());
        HttpResponse::json(200, &response)
    }

    fn shared(&self, key: &str, generate: impl FnOnce() -> Result<(), ()>) -> Result<(), ()> {
        let job = self
            .running
            .lock()
            .unwrap()
            .entry(key.to_owned())
            .or_default()
            .clone();
        let result = job.get_or_init(generate);
        let mut running = self.running.lock().unwrap();
        if running
            .get(key)
            .is_some_and(|active| Arc::ptr_eq(active, &job))
        {
            running.remove(key);
        }
        *result
    }
}

fn lesson_key(id: &ClipId, context: &SentenceContext, language: &str) -> String {
    let identity = json!(["v1", id.as_str(), context, language]);
    Sha256::digest(identity.to_string().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn respond(
    ctx: &AppContext,
    id: ClipId,
    seg_id: u32,
    generate: bool,
    question: Option<&[u8]>,
) -> HttpResponse {
    let settings = ctx.online.settings.lock().unwrap().clone();
    if (generate || question.is_some()) && !settings.enabled {
        return HttpResponse::error(409, "Coach disabled");
    }
    let clip = match ctx.store.load_transcription_source(&id) {
        Ok(c) if c.id == id => c,
        Ok(_) => return HttpResponse::error(400, "Clip ID mismatch"),
        Err(e) => return HttpResponse::from_core_error(e),
    };
    let context = match clip.sentence_context(seg_id) {
        Ok(c) => c,
        Err(e) => return HttpResponse::from_core_error(e),
    };
    let key = lesson_key(&id, &context, &settings.language);
    let cache = match ctx.store.lesson_cache(&id, &key) {
        Ok(cache) => cache,
        Err(e) => return HttpResponse::from_core_error(e),
    };
    let mut lesson = cache.load().ok().flatten();
    let failed = || HttpResponse::error(502, "Coach unavailable");
    if let Some(body) = question {
        let Ok(q) = serde_json::from_slice::<Question>(body) else {
            return HttpResponse::error(400, "Invalid question");
        };
        if body.len() > 256 * 1024 || q.lesson_key != key || !q.valid(&context) {
            return HttpResponse::error(409, "Check question and selection");
        }
        return match q.answer(&settings, &context, lesson.as_ref()) {
            Ok(answer) => HttpResponse::json(200, &json!({"answer":answer})),
            Err(()) => failed(),
        };
    }
    // Both teaching languages target Simplified Chinese for the translation.
    // Borrow just that field, never the explanation or its readiness state.
    let other_translation = || {
        let other = if settings.language == "zh" {
            "en"
        } else {
            "zh"
        };
        let other_key = lesson_key(&id, &context, other);
        let cache = ctx.store.lesson_cache(&id, &other_key).ok()?;
        cache.load().ok()?.map(|lesson| lesson.translation)
    };
    if generate && lesson.is_none() {
        let result = ctx.online.shared(&key, || {
            if cache.load().map_err(|_| ())?.is_some() {
                return Ok(());
            }
            let mut generated = lesson::generate(&settings, &context)?;
            if let Some(saved) = other_translation() {
                generated.translation = saved;
            }
            cache.save(seg_id, &context, generated).map_err(|_| ())
        });
        if result.is_err() {
            return failed();
        }
        lesson = cache.load().ok().flatten();
        if lesson.is_none() {
            return failed();
        }
    }
    let segment = Segment {
        id: seg_id,
        text: context.sentence.clone(),
        original_start_ms: context.start_ms,
        original_end_ms: context.end_ms,
        ..clip
            .segment(seg_id)
            .expect("validated by sentence_context")
            .clone()
    };
    let mut data = json!(ctx.coach.analyze_segment(&segment));
    data["coach_enabled"] = json!(settings.enabled);
    data["language"] = json!(settings.language);
    data["lesson_key"] = json!(key);
    data["ai_ready"] = json!(lesson.is_some());
    if let Some(lesson) = lesson {
        data["translation"] = json!(lesson.translation);
        data["examples"] = json!(lesson.examples);
        data["explanations"] = json!(lesson.sections());
    } else {
        let translation =
            other_translation().or_else(|| ctx.store.context_translation(&clip, seg_id, &context));
        data["translation"] = json!(translation);
    }
    data["context"] = json!(context);
    HttpResponse::json(200, &data)
}

#[test]
fn credentials_stay_with_one_endpoint_for_one_session() {
    let root = std::env::temp_dir().join(format!("mora-coach-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let coach = Coach::new(&root);
    let update = |url, key, enabled| {
        let body =
            json!({"endpoint":url,"model":"fake","api_key":key,"enabled":enabled,"language":"en"});
        let result = coach.settings(Some(body.to_string().as_bytes()));
        assert_eq!(result.status, 200);
        assert!(!result.body.windows(10).any(|s| s == b"secret-123"));
        serde_json::from_slice::<serde_json::Value>(&result.body).unwrap()["has_key"]
            .as_bool()
            .unwrap()
    };
    let first = "https://one.example/v1";
    assert!(update(first, "secret-123", true));
    assert!(update(first, "", true));
    assert!(!fs::read_to_string(&coach.path)
        .unwrap()
        .contains("secret-123"));
    let reopened = Coach::new(&root);
    let settings = reopened.settings.lock().unwrap();
    assert_eq!(settings.language, "en");
    assert!(!settings.enabled && settings.api_key.is_empty());
    assert!(!update("https://two.example/v1", "", true));
    assert!(update(first, "secret-123", true));
    assert!(!update(first, "", false));
    fs::remove_dir_all(root).unwrap();
}
