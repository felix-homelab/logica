//! Stacked decoders in a session (ADR 0015, `docs/architecture.md`): a decoder that reads the
//! frames and packets another decoder of the capture holds, not channels. It is fed from where it
//! got to in that decoder's output, so it follows a live decode at the cost of the new data only.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use logica_core::Sample;
use logica_protocols::analyse::decoding_protocol;
use logica_protocols::stack::{Below, StackSetup, StackedDecoder};
use logica_protocols::stream::collect_into;
use logica_protocols::types::{DecodeResult, SettingSpec, Settings};
use logica_protocols::{Protocol, Registry};

use crate::cmd::decoders::article;
use crate::state::{Decoder, DecoderConfig};

/// "an SPI", "an SPI or I2C": the decoders a stacked protocol reads.
fn below_names(registry: &Registry, ids: &[&str]) -> String {
    let names: Vec<&str> = ids.iter().map(|id| registry.get(id).map_or(*id, |p| p.name())).collect();
    format!("{} {}", article(names.first().copied().unwrap_or("")), names.join(" or "))
}

/// What a protocol reads, checked against a configuration: channels (`false`) or the decoder
/// named by `input` (`true`). An error says what to give instead.
pub fn reads_decoder(registry: &Registry, cfg: &DecoderConfig) -> Result<bool, String> {
    // an unknown protocol is reported by the decode itself
    let Ok(p) = decoding_protocol(registry, &cfg.protocol) else { return Ok(cfg.input.is_some()) };
    let on = p.stacks_on();
    match (&cfg.input, on.is_empty()) {
        (None, true) => Ok(false),
        (Some(_), true) => Err(format!(
            "{} reads channels, not another decoder. Leave input out and give its roles.",
            p.name()
        )),
        (None, false) => Err(format!(
            "{} reads {} decoder, not channels. Add that decoder first and give its id as input.",
            p.name(),
            below_names(registry, on)
        )),
        (Some(_), false) if cfg.roles.values().any(Option::is_some) => {
            Err(format!("{} takes its channels from the decoder it reads. Leave the roles empty.", p.name()))
        }
        (Some(_), false) => Ok(true),
    }
}

/// What the stacked protocol `p` with `settings` is created from on a decoder `below` of `b`.
fn setup(
    p: &dyn Protocol,
    settings: &Settings,
    b: &dyn Protocol,
    below: &DecoderConfig,
    rate: f64,
) -> StackSetup {
    StackSetup {
        sample_rate_hz: rate,
        below: Below {
            protocol: b.id().into(),
            settings: SettingSpec::with_defaults(b.settings(), &below.settings),
            roles: below.roles.iter().filter(|(_, ch)| ch.is_some()).map(|(k, _)| k.clone()).collect(),
        },
        settings: SettingSpec::with_defaults(p.settings(), settings),
    }
}

/// A stacked protocol that can read a decoder, with whether the decoded data reads as it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StackOption {
    /// The stacked protocol's id: `decoder.add` takes it as `protocol`, with the decoder's id as
    /// `input`.
    pub protocol: String,
    pub name: String,
    /// Whether what the decoder decoded reads as this protocol. A suggestion: nothing is added.
    pub found: bool,
    /// Why it was found, or why not.
    pub because: String,
    /// Settings read off the decoded data, for `decoder.add`; the others keep their defaults.
    pub settings: Settings,
    /// The decoder of this protocol that reads the decoder already, if there is one.
    pub decoder: Option<String>,
}

/// The stacked protocols that can read the decoder `id`: found ones first, then by name.
pub fn options(
    registry: &Registry,
    decoders: &BTreeMap<String, Decoder>,
    id: &str,
    rate: f64,
) -> Vec<StackOption> {
    let Some(below) = decoders.get(id) else { return Vec::new() };
    let Ok(b) = decoding_protocol(registry, &below.config.protocol) else { return Vec::new() };
    let mut all: Vec<StackOption> = registry
        .all()
        .iter()
        .filter(|p| p.has_decoder() && p.stacks_on().contains(&b.id()))
        .map(|p| {
            let s = setup(p.as_ref(), &Settings::new(), b, &below.config, rate);
            let (found, because, settings) = match p.recognise(&s, &below.result) {
                Some(r) => (r.found, r.because, r.settings),
                None => (
                    false,
                    format!(
                        "{} does not tell from the data whether it fits. Add it to see what it reads.",
                        p.name()
                    ),
                    Settings::new(),
                ),
            };
            let decoder = decoders
                .iter()
                .find(|(_, d)| d.config.input.as_deref() == Some(id) && d.config.protocol == p.id())
                .map(|(k, _)| k.clone());
            StackOption { protocol: p.id().into(), name: p.name().into(), found, because, settings, decoder }
        })
        .collect();
    all.sort_by(|a, b| b.found.cmp(&a.found).then_with(|| a.name.cmp(&b.name)));
    all
}

/// A stacked decoder and how much of the decoder below it has read.
pub struct LiveStack {
    decoder: Box<dyn StackedDecoder>,
    frames: usize,
    packets: usize,
}

impl LiveStack {
    /// A stacked decoder for `cfg` on a decoder with the configuration `below`.
    pub fn new(
        registry: &Registry,
        cfg: &DecoderConfig,
        below_id: &str,
        below: &DecoderConfig,
        sample_rate_hz: f64,
    ) -> Result<Self, String> {
        let p = decoding_protocol(registry, &cfg.protocol)?;
        let b = decoding_protocol(registry, &below.protocol)?;
        if !p.stacks_on().contains(&b.id()) {
            return Err(format!(
                "{} reads {} decoder; {} ({below_id}) is {} {} decoder.",
                p.name(),
                below_names(registry, p.stacks_on()),
                below.name,
                article(b.name()),
                b.name()
            ));
        }
        let setup = setup(p, &cfg.settings, b, below, sample_rate_hz);
        Ok(LiveStack { decoder: p.stacked(&setup, None)?, frames: 0, packets: 0 })
    }

    /// The decoder below forgot `frames` and `packets` from its front (a ring capture).
    pub fn shift(&mut self, frames: usize, packets: usize) {
        self.frames = self.frames.saturating_sub(frames);
        self.packets = self.packets.saturating_sub(packets);
    }

    /// Reads what `below` holds beyond what was read before and appends what the decoder
    /// emitted to `into`. Returns whether anything was appended.
    pub fn advance(&mut self, below: &DecodeResult, into: &mut DecodeResult) -> bool {
        let frames = &below.frames[self.frames.min(below.frames.len())..];
        let packets = &below.packets[self.packets.min(below.packets.len())..];
        if frames.is_empty() && packets.is_empty() {
            return false;
        }
        self.decoder.push(frames, packets);
        self.frames = below.frames.len();
        self.packets = below.packets.len();
        let before = (into.frames.len(), into.packets.len(), into.notes.len());
        collect_into(into, self.decoder.drain());
        (into.frames.len(), into.packets.len(), into.notes.len()) != before
    }

    /// The decoder below is complete and the capture ends at `end`: reads the rest and lets the
    /// decoder emit what is pending.
    pub fn finish(mut self, below: &DecodeResult, end: Sample, into: &mut DecodeResult) {
        self.advance(below, into);
        self.decoder.finish(end);
        collect_into(into, self.decoder.drain());
    }
}

/// The decoders' ids with every decoder after the one it reads (ids in order otherwise). A
/// decoder whose input is missing comes last.
pub fn order(decoders: &BTreeMap<String, Decoder>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(decoders.len());
    let mut left: Vec<&String> = decoders.keys().collect();
    while !left.is_empty() {
        let before = left.len();
        left.retain(|id| {
            let ready = decoders[*id].config.input.as_ref().is_none_or(|i| out.contains(i));
            if ready {
                out.push((*id).clone());
            }
            !ready
        });
        if left.len() == before {
            out.extend(left.drain(..).cloned());
        }
    }
    out
}

/// The decoders that read `id`, directly.
pub fn readers(decoders: &BTreeMap<String, Decoder>, id: &str) -> Vec<String> {
    decoders.iter().filter(|(_, d)| d.config.input.as_deref() == Some(id)).map(|(k, _)| k.clone()).collect()
}
