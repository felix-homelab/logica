//! Custom protocols written as JSON (`docs/architecture.md`): data, not code, so sharing them is safe. Two
//! families: "pulse-code" (a single line where bit values are pulse lengths, see
//! [`crate::pulsecode`]) and "preset" (an existing protocol with fixed settings and its own name,
//! such as DMX512 = UART at 250,000 baud, 8N2; detected when the base protocol is detected with
//! matching settings, and decoded by the base decoder).

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::protocol::{DetectContext, DetectorOutput, Origin, Protocol, ProtocolInfo};
use crate::pulsecode::{InfoSpec, PulseCode, PulseCodeConfig};
use crate::stream::{DecoderSetup, StreamDecoder};
use crate::types::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresetConfig {
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    /// Id of the protocol this is a variant of, such as "uart".
    pub base: String,
    pub settings: Settings,
    /// Settings that must match for a detection to count (default: all of `settings`). Numbers
    /// match within 3 %.
    pub r#match: Option<Vec<String>>,
    pub info: InfoSpec,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "family", rename_all = "kebab-case")]
pub enum CustomConfig {
    PulseCode(PulseCodeConfig),
    Preset(PresetConfig),
}

impl CustomConfig {
    pub fn id(&self) -> &str {
        match self {
            CustomConfig::PulseCode(c) => &c.id,
            CustomConfig::Preset(c) => &c.id,
        }
    }
}

/// A text from the config as it may appear in a message: a person's own words, but not all of a
/// megabyte of them.
fn shown(s: &str) -> String {
    const MOST: usize = 120;
    match s.char_indices().nth(MOST) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// What a config may hold. A decoder tries every frame shape at every edge and keeps every
/// field and segment in its state, so a list of a hundred thousand of them would only slow the
/// decode down; no real protocol comes near these.
mod limit {
    pub const ID_CHARS: usize = 64;
    pub const FRAMES: usize = 64;
    pub const SEGMENTS: usize = 256;
    pub const FIELDS: usize = 256;
    pub const CHECKS: usize = 256;
    pub const POSITIONS: usize = 256;
    pub const BYTE_LABELS: usize = 1024;
    /// Bits in a frame (WS2812 strips are the longest shipped: a million).
    pub const BITS: f64 = 1_000_000.0;
    /// Bits in a decoded word or a field: a value is held in 64 bits.
    pub const WORD_BITS: f64 = 64.0;
    /// Byte positions in a frame of that many bits.
    pub const BYTE_POSITION: f64 = BITS / 8.0;
}

struct Checker {
    errors: Vec<String>,
}

fn is_text(v: Option<&Value>) -> bool {
    v.and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
}

impl Checker {
    fn text(&mut self, o: &Map<String, Value>, key: &str, path: &str, required: bool) {
        if o.get(key).is_none() && !required {
            return;
        }
        if !is_text(o.get(key)) {
            self.errors.push(format!("{path}.{key} must be a non-empty text."));
        }
    }
    fn num(&mut self, o: &Map<String, Value>, key: &str, path: &str, required: bool, min: Option<f64>) {
        self.num_between(o, key, path, required, min, None);
    }
    fn num_between(
        &mut self,
        o: &Map<String, Value>,
        key: &str,
        path: &str,
        required: bool,
        min: Option<f64>,
        max: Option<f64>,
    ) {
        if o.get(key).is_none() && !required {
            return;
        }
        let ok = o
            .get(key)
            .and_then(Value::as_f64)
            .is_some_and(|n| n.is_finite() && min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m));
        if !ok {
            let sig = |x| crate::format::sig(x, 17);
            let bounds = match (min, max) {
                (Some(a), Some(b)) => format!(" from {} to {}", sig(a), sig(b)),
                (Some(a), None) => format!(" of at least {}", sig(a)),
                (None, Some(b)) => format!(" of at most {}", sig(b)),
                (None, None) => String::new(),
            };
            self.errors.push(format!("{path}.{key} must be a number{bounds}."));
        }
    }
    /// A position in a frame: a whole number from 0 up to what the longest frame has.
    fn position(&mut self, v: Option<&Value>, path: &str) {
        if !v.and_then(Value::as_u64).is_some_and(|n| (n as f64) <= limit::BYTE_POSITION) {
            self.errors.push(format!("{path} must be a whole number from 0 to {}.", limit::BYTE_POSITION));
        }
    }
    fn positions(&mut self, list: &[Value], path: &str) {
        for (i, v) in list.iter().enumerate() {
            self.position(Some(v), &format!("{path}[{i}]"));
        }
    }
    /// A list that may have `max` entries at most.
    fn at_most(&mut self, list: &[Value], max: usize, path: &str, what: &str) -> bool {
        if list.len() > max {
            self.errors.push(format!("{path} has {} {what}; at most {max} are supported.", list.len()));
            return false;
        }
        true
    }
    fn one_of(&mut self, o: &Map<String, Value>, key: &str, path: &str, values: &[&str], required: bool) {
        if o.get(key).is_none() && !required {
            return;
        }
        if !o.get(key).and_then(Value::as_str).is_some_and(|v| values.contains(&v)) {
            let list = values.iter().map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join(", ");
            self.errors.push(format!("{path}.{key} must be one of: {list}."));
        }
    }
    fn range(&mut self, o: &Map<String, Value>, key: &str, path: &str) {
        let ok = o.get(key).and_then(Value::as_array).is_some_and(|r| {
            let n: Vec<Option<f64>> = r.iter().map(Value::as_f64).collect();
            r.len() == 2
                && n.iter().all(|x| x.is_some_and(|x| x.is_finite() && x >= 0.0))
                && n[0].unwrap_or(0.0) <= n[1].unwrap_or(0.0)
                && n[1].unwrap_or(0.0) > 0.0
        });
        if !ok {
            self.errors.push(format!(
                "{path}.{key} must be [min, max] in microseconds, with min <= max and max above 0."
            ));
        }
    }
    fn info(&mut self, info: Option<&Value>, path: &str) {
        let Some(info) = info.and_then(Value::as_object) else {
            self.errors
                .push(format!("{path} must be an object with what, confirm, decoderTips and lookalikes."));
            return;
        };
        for k in ["what", "confirm", "decoderTips", "lookalikes"] {
            self.text(info, k, path, true);
        }
    }
    fn segments(&mut self, list: Option<&Value>, path: &str) {
        let Some(list) = list.and_then(Value::as_array) else {
            self.errors.push(format!("{path} must be a list of segments."));
            return;
        };
        if !self.at_most(list, limit::SEGMENTS, path, "segments") {
            return;
        }
        for (i, s) in list.iter().enumerate() {
            let p = format!("{path}[{i}]");
            let Some(s) = s.as_object() else {
                self.errors.push(format!("{p} must be an object."));
                continue;
            };
            self.one_of(s, "level", &p, &["high", "low"], true);
            self.num(s, "minUs", &p, true, Some(0.0));
            self.num(s, "maxUs", &p, true, Some(0.0));
            if let (Some(a), Some(b)) =
                (s.get("minUs").and_then(Value::as_f64), s.get("maxUs").and_then(Value::as_f64))
            {
                if a > b {
                    self.errors.push(format!("{p}: minUs is larger than maxUs."));
                } else if b <= 0.0 {
                    self.errors.push(format!(
                        "{p}: maxUs must be above 0; a segment that lasts no time cannot be seen."
                    ));
                }
            }
            self.text(s, "label", &p, false);
        }
    }
}

/// Checks a parsed JSON value and returns a usable config, or every problem with its path.
pub fn validate(raw: &Value, taken_ids: &[&str]) -> Result<CustomConfig, Vec<String>> {
    let Some(o) = raw.as_object() else { return Err(vec!["The config must be a JSON object.".into()]) };
    let mut c = Checker { errors: Vec::new() };
    c.one_of(o, "family", "config", &["pulse-code", "preset"], true);
    c.text(o, "id", "config", true);
    c.text(o, "name", "config", true);
    c.text(o, "group", "config", false);
    if let Some(id) = o.get("id").and_then(Value::as_str) {
        let ok = id.chars().next().is_some_and(|f| f.is_ascii_lowercase() || f.is_ascii_digit())
            && id.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-');
        if !ok {
            c.errors.push("config.id may only use lowercase letters, digits and \"-\".".into());
        }
        if id.chars().count() > limit::ID_CHARS {
            c.errors.push(format!("config.id may have at most {} characters.", limit::ID_CHARS));
        }
        if taken_ids.contains(&id) {
            c.errors
                .push(format!("config.id \"{id}\" is already used by a built-in protocol. Pick another id."));
        }
    }
    c.info(o.get("info"), "config.info");
    match o.get("family").and_then(Value::as_str) {
        Some("pulse-code") => {
            c.one_of(o, "idle", "config", &["high", "low"], true);
            c.one_of(o, "bitOrder", "config", &["msb", "lsb"], true);
            c.num(o, "minIdleUs", "config", false, Some(0.0));
            c.num_between(o, "wordBits", "config", false, Some(1.0), Some(limit::WORD_BITS));
            match o.get("frames").and_then(Value::as_array) {
                Some(frames) if !frames.is_empty() => {
                    if !c.at_most(frames, limit::FRAMES, "config.frames", "frame shapes") {
                        return Err(c.errors);
                    }
                    for (i, f) in frames.iter().enumerate() {
                        let p = format!("config.frames[{i}]");
                        let Some(f) = f.as_object() else {
                            c.errors.push(format!("{p} must be an object."));
                            continue;
                        };
                        c.text(f, "name", &p, true);
                        c.segments(f.get("preamble"), &format!("{p}.preamble"));
                        if f.get("trailer").is_some() {
                            c.segments(f.get("trailer"), &format!("{p}.trailer"));
                        }
                        if let Some(bit) = f.get("bit") {
                            match bit.as_object() {
                                Some(b) => {
                                    c.one_of(b, "first", &format!("{p}.bit"), &["high", "low"], true);
                                    c.one_of(b, "encoding", &format!("{p}.bit"), &["first", "second"], true);
                                    for k in ["zero", "one", "other"] {
                                        c.range(b, k, &format!("{p}.bit"));
                                    }
                                    if b.get("zero").is_some_and(Value::is_array)
                                        && b.get("zero") == b.get("one")
                                    {
                                        c.errors.push(format!(
                                            "{p}.bit: zero and one are the same range, so a 0 could not be told from a 1."
                                        ));
                                    }
                                }
                                None => c.errors.push(format!("{p}.bit must be an object.")),
                            }
                            match f.get("bits").and_then(Value::as_object) {
                                Some(n) => {
                                    let bp = format!("{p}.bits");
                                    c.num_between(n, "min", &bp, true, Some(0.0), Some(limit::BITS));
                                    c.num_between(n, "max", &bp, true, Some(1.0), Some(limit::BITS));
                                    if let (Some(a), Some(b)) = (
                                        n.get("min").and_then(Value::as_f64),
                                        n.get("max").and_then(Value::as_f64),
                                    ) && a > b
                                    {
                                        c.errors.push(format!("{bp}: min is larger than max."));
                                    }
                                }
                                None => c.errors.push(format!(
                                    "{p}.bits must be {{ \"min\": n, \"max\": n }} when bit is given."
                                )),
                            }
                        }
                        if f.get("preamble").and_then(Value::as_array).is_some_and(Vec::is_empty)
                            && f.get("bit").is_none()
                        {
                            c.errors.push(format!("{p} needs a preamble or a bit definition."));
                        }
                    }
                }
                _ => c.errors.push("config.frames must list at least one frame shape.".into()),
            }
            if let Some(fields) = o.get("fields") {
                match fields.as_array() {
                    Some(list) => {
                        if !c.at_most(list, limit::FIELDS, "config.fields", "fields") {
                            return Err(c.errors);
                        }
                        for (i, f) in list.iter().enumerate() {
                            let p = format!("config.fields[{i}]");
                            let Some(f) = f.as_object() else {
                                c.errors.push(format!("{p} must be an object."));
                                continue;
                            };
                            c.text(f, "name", &p, true);
                            c.num_between(f, "bits", &p, true, Some(1.0), Some(limit::WORD_BITS));
                            c.num(f, "scale", &p, false, None);
                            c.text(f, "unit", &p, false);
                            c.one_of(f, "signed", &p, &["twos", "sign-magnitude"], false);
                        }
                    }
                    None => c.errors.push("config.fields must be a list.".into()),
                }
            }
            if let Some(checks) = o.get("checks") {
                match checks.as_array() {
                    Some(list) => {
                        if !c.at_most(list, limit::CHECKS, "config.checks", "checks") {
                            return Err(c.errors);
                        }
                        for (i, k) in list.iter().enumerate() {
                            let p = format!("config.checks[{i}]");
                            let Some(k) = k.as_object() else {
                                c.errors.push(format!("{p} must be an object."));
                                continue;
                            };
                            c.one_of(k, "kind", &p, &["sum8", "inverse"], true);
                            let kind = k.get("kind").and_then(Value::as_str);
                            if kind == Some("sum8") {
                                let positions = k.get("bytes").and_then(Value::as_array);
                                if positions.is_none() || !k.get("equals").is_some_and(Value::is_number) {
                                    c.errors.push(format!("{p}: sum8 needs \"bytes\" (positions) and \"equals\" (position of the checksum)."));
                                } else if let Some(list) = positions {
                                    if c.at_most(list, limit::POSITIONS, &format!("{p}.bytes"), "positions") {
                                        c.positions(list, &format!("{p}.bytes"));
                                    }
                                    c.position(k.get("equals"), &format!("{p}.equals"));
                                    if k.get("equals").is_some_and(|e| list.contains(e)) {
                                        c.errors.push(format!("{p}: the checksum position is one of the bytes it sums, so it could never be right."));
                                    }
                                }
                            }
                            if kind == Some("inverse") {
                                if !k.get("a").is_some_and(Value::is_number)
                                    || !k.get("b").is_some_and(Value::is_number)
                                {
                                    c.errors
                                        .push(format!("{p}: inverse needs byte positions \"a\" and \"b\"."));
                                } else {
                                    c.position(k.get("a"), &format!("{p}.a"));
                                    c.position(k.get("b"), &format!("{p}.b"));
                                    if k.get("a") == k.get("b") {
                                        c.errors.push(format!("{p}: a byte is never the inverse of itself; \"a\" and \"b\" must be different positions."));
                                    }
                                }
                            }
                        }
                    }
                    None => c.errors.push("config.checks must be a list.".into()),
                }
            }
            if let Some(labels) = o.get("byteLabels") {
                match labels.as_object() {
                    Some(map) if map.len() > limit::BYTE_LABELS => c.errors.push(format!(
                        "config.byteLabels has {} entries; at most {} are supported.",
                        map.len(),
                        limit::BYTE_LABELS
                    )),
                    Some(map) => {
                        for (key, name) in map {
                            let is_value = (2..=16).contains(&key.len())
                                && key.chars().all(|ch| matches!(ch, '0'..='9' | 'A'..='F'));
                            if !is_value {
                                c.errors.push(format!(
                                    "config.byteLabels key \"{}\" must be a word value in capitals hexadecimal, such as \"CC\".",
                                    key.chars().take(40).collect::<String>()
                                ));
                            } else if !is_text(Some(name)) {
                                c.errors.push(format!("config.byteLabels.{key} must be a non-empty text."));
                            }
                        }
                    }
                    None => {
                        c.errors.push("config.byteLabels must be an object of names by byte value.".into())
                    }
                }
            }
            if let Some(list) = o.get("labelPositions") {
                match list.as_array() {
                    Some(list) => {
                        if c.at_most(list, limit::POSITIONS, "config.labelPositions", "positions") {
                            c.positions(list, "config.labelPositions");
                        }
                    }
                    None => c.errors.push("config.labelPositions must be a list of word positions.".into()),
                }
            }
        }
        Some("preset") => {
            c.text(o, "base", "config", true);
            if !o.get("settings").is_some_and(Value::is_object) {
                c.errors.push(
                    "config.settings must be an object of setting values, e.g. { \"baud\": 250000 }.".into(),
                );
            }
            if let Some(m) = o.get("match")
                && !m.as_array().is_some_and(|a| a.iter().all(Value::is_string))
            {
                c.errors.push("config.match must be a list of setting names.".into());
            }
        }
        _ => {}
    }
    if !c.errors.is_empty() {
        return Err(c.errors);
    }
    serde_json::from_value(raw.clone())
        .map_err(|e| vec![format!("The config cannot be read: {}.", shown(&e.to_string()))])
}

/// Parses and validates JSON text.
pub fn parse(text: &str, taken_ids: &[&str]) -> Result<CustomConfig, Vec<String>> {
    let v: Value =
        serde_json::from_str(text).map_err(|e| vec![format!("The text is not valid JSON: {e}.")])?;
    validate(&v, taken_ids)
}

fn js_string(v: &SettingValue) -> String {
    match v {
        SettingValue::Number(n) => format!("{n}"),
        SettingValue::Text(t) => t.clone(),
        SettingValue::Bool(b) => b.to_string(),
    }
}

fn same_setting(a: Option<&SettingValue>, b: &SettingValue) -> bool {
    match (a, b) {
        (Some(SettingValue::Number(x)), SettingValue::Number(y)) => (x - y).abs() <= y.abs() * 0.03,
        (Some(a), b) => js_string(a) == js_string(b),
        (None, _) => false,
    }
}

/// A preset: an existing protocol with fixed settings.
pub struct Preset {
    cfg: PresetConfig,
    base: Arc<dyn Protocol>,
    origin: Origin,
    settings: Vec<SettingSpec>,
    info: ProtocolInfo,
}

impl Preset {
    fn keys(&self) -> Vec<String> {
        self.cfg.r#match.clone().unwrap_or_else(|| self.cfg.settings.keys().cloned().collect())
    }
    fn key_text(&self) -> String {
        self.keys()
            .iter()
            .map(|k| format!("{k} {}", self.cfg.settings.get(k).map_or(String::new(), js_string)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Protocol for Preset {
    fn id(&self) -> &str {
        &self.cfg.id
    }
    fn name(&self) -> &str {
        &self.cfg.name
    }
    fn group(&self) -> &str {
        self.cfg.group.as_deref().unwrap_or_else(|| self.base.group())
    }
    fn origin(&self) -> Origin {
        self.origin
    }
    fn info(&self) -> &ProtocolInfo {
        &self.info
    }
    fn roles(&self) -> &[RoleSpec] {
        self.base.roles()
    }
    fn settings(&self) -> &[SettingSpec] {
        &self.settings
    }
    fn describe(&self, s: &Settings) -> String {
        self.base.describe(s)
    }
    fn detect(&self, ctx: &DetectContext<'_>) -> Option<DetectorOutput> {
        let out = ctx.detect(self.base.as_ref())?;
        let keys = self.keys();
        let detections: Vec<Detection> = out
            .detections
            .into_iter()
            .filter(|d| {
                keys.iter()
                    .all(|k| self.cfg.settings.get(k).is_some_and(|v| same_setting(d.settings.get(k), v)))
            })
            .map(|mut d| {
                let mut merged = d.settings.clone();
                merged.extend(self.cfg.settings.clone());
                d.protocol_id = self.cfg.id.clone();
                d.settings = SettingSpec::with_defaults(&self.settings, &merged);
                d.confidence = (d.confidence + 0.05).min(1.0);
                d.evidence.push(evidence(
                    format!(
                        "The {} settings match the {} preset ({}).",
                        self.base.name(),
                        self.cfg.name,
                        self.key_text()
                    ),
                    true,
                ));
                d
            })
            .collect();
        let rejections = if detections.is_empty() {
            vec![Rejection {
                protocol_id: self.cfg.id.clone(),
                because: format!(
                    "no {} line here has the {} settings ({})",
                    self.base.name(),
                    self.cfg.name,
                    self.key_text()
                ),
            }]
        } else {
            vec![]
        };
        Some(DetectorOutput { detections, rejections })
    }
    fn has_decoder(&self) -> bool {
        self.base.has_decoder()
    }
    fn decoder(
        &self,
        setup: &DecoderSetup,
        snapshot: Option<Value>,
    ) -> Result<Box<dyn StreamDecoder>, String> {
        self.base.decoder(setup, snapshot)
    }
}

/// What a preset must be able to say about its base: that it decodes channels, and that every
/// setting it fixes exists there with a value of the right kind that the base accepts.
fn check_preset(p: &PresetConfig, base: &dyn Protocol) -> Result<(), String> {
    let name = shown(&p.name);
    let base_id = shown(&p.base);
    if !base.stacks_on().is_empty() || !base.has_decoder() {
        return Err(match base.alias_of() {
            Some(real) => format!(
                "The preset \"{name}\" is based on \"{base_id}\", which is another name for \"{real}\" and has no decoder of its own. Base it on \"{real}\"."
            ),
            None if !base.stacks_on().is_empty() => format!(
                "The preset \"{name}\" is based on \"{base_id}\", which reads what another decoder decoded, not channels. A preset can only be based on a decoder of channels."
            ),
            None => format!("The preset \"{name}\" is based on \"{base_id}\", which has no decoder."),
        });
    }
    let known: Vec<&str> = base.settings().iter().map(|s| s.key.as_str()).collect();
    for (key, value) in &p.settings {
        let Some(spec) = base.settings().iter().find(|s| &s.key == key) else {
            return Err(format!(
                "The preset \"{name}\" sets \"{}\", which \"{base_id}\" does not have. Its settings are: {}.",
                shown(key),
                if known.is_empty() { "none".to_string() } else { known.join(", ") }
            ));
        };
        let bad = |why: String| {
            Err(format!("The preset \"{name}\" sets \"{key}\" to {}, but {why}.", shown(&js_string(value))))
        };
        match (&spec.kind, value) {
            (SettingKind::Number { min, max, .. }, SettingValue::Number(n)) => {
                if !n.is_finite() || min.is_some_and(|m| *n < m) || max.is_some_and(|m| *n > m) {
                    let range = match (min, max) {
                        (Some(a), Some(b)) => format!(
                            "{key} takes a number from {} to {}",
                            crate::format::sig(*a, 17),
                            crate::format::sig(*b, 17)
                        ),
                        _ => format!("{key} takes a finite number"),
                    };
                    return bad(range);
                }
            }
            (SettingKind::Number { .. }, _) => return bad(format!("{key} takes a number")),
            // a choice of numbers may be written as a number (`"stopBits": 2`)
            (SettingKind::Choice { options, .. }, SettingValue::Text(_) | SettingValue::Number(_)) => {
                let given = js_string(value);
                if !options.iter().any(|(o, _)| *o == given) {
                    let list = options.iter().map(|(o, _)| format!("\"{o}\"")).collect::<Vec<_>>().join(", ");
                    return bad(format!("{key} takes one of {list}"));
                }
            }
            (SettingKind::Choice { .. }, SettingValue::Bool(_)) => {
                return bad(format!("{key} takes one of its choices, not true or false"));
            }
            (SettingKind::Boolean { .. }, SettingValue::Bool(_)) => {}
            (SettingKind::Boolean { .. }, _) => return bad(format!("{key} takes true or false")),
        }
    }
    for key in p.r#match.iter().flatten() {
        if !p.settings.contains_key(key) {
            return Err(format!(
                "The preset \"{name}\" matches on \"{}\", which it does not set. List it in settings, or leave it out of match.",
                shown(key)
            ));
        }
    }
    Ok(())
}

/// Builds a protocol from a validated config; a preset needs its base protocol.
pub fn compile(
    cfg: CustomConfig,
    lookup: &dyn Fn(&str) -> Option<Arc<dyn Protocol>>,
    origin: Origin,
) -> Result<Arc<dyn Protocol>, String> {
    match cfg {
        CustomConfig::PulseCode(p) => Ok(Arc::new(PulseCode::new(p, origin))),
        CustomConfig::Preset(p) => {
            let base = lookup(&p.base).ok_or_else(|| {
                format!(
                    "The preset \"{}\" is based on \"{}\", which is not a known protocol.",
                    shown(&p.name),
                    shown(&p.base)
                )
            })?;
            check_preset(&p, base.as_ref())?;
            let settings = base
                .settings()
                .iter()
                .map(|s| {
                    let mut s = s.clone();
                    if let Some(v) = p.settings.get(&s.key) {
                        match (&mut s.kind, v) {
                            (SettingKind::Number { default, .. }, SettingValue::Number(n)) => *default = *n,
                            (
                                SettingKind::Choice { default, .. },
                                SettingValue::Text(_) | SettingValue::Number(_),
                            ) => *default = js_string(v),
                            (SettingKind::Boolean { default }, SettingValue::Bool(b)) => *default = *b,
                            _ => {}
                        }
                    }
                    s
                })
                .collect();
            Ok(Arc::new(Preset { info: p.info.to_info(), cfg: p, base, origin, settings }))
        }
    }
}

/// The built-in protocols that are data: 1-Wire, DHT, WS2812, NEC infrared and the DMX512 preset.
pub const BUILT_IN_JSON: [(&str, &str); 5] = [
    ("onewire", include_str!("../data/onewire.json")),
    ("dht", include_str!("../data/dht.json")),
    ("ws2812", include_str!("../data/ws2812.json")),
    ("ir-nec", include_str!("../data/ir-nec.json")),
    ("dmx512", include_str!("../data/dmx512.json")),
];

/// The template offered when someone writes their own protocol.
pub const TEMPLATE_JSON: &str = include_str!("../data/custom-template.json");

/// A built-in data protocol, by id.
pub fn built_in_config(id: &str) -> Option<CustomConfig> {
    let (_, text) = BUILT_IN_JSON.iter().find(|(k, _)| *k == id)?;
    parse(text, &[]).ok()
}
