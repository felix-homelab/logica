//! Command handlers, and the one table that binds every command name to its input type, output
//! type and handler. The JSON Schema of the contract is generated from the same table.

mod analog;
mod analysis;
pub(crate) mod decoders;
pub(crate) mod devices;
mod edit;
mod export;
pub(crate) mod files;
mod firmware;
pub(crate) mod held;
mod session;
mod trigger;
mod waveform;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use logica_core::Sample;

use crate::contract::{CommandError, ErrorCode, Invocation};
use crate::engine::{Ctx, Done, Engine, err};

pub use analog::*;
pub use analysis::*;
pub use decoders::*;
pub use devices::*;
pub use edit::*;
pub use export::*;
pub use files::*;
pub use firmware::*;
pub use held::HeldInputs;
pub use session::*;
pub use trigger::{HardwareTrigger, SoftwareTrigger, TriggerKinds, TriggerStep};
pub use waveform::*;

fn parse<T: DeserializeOwned>(command: &str, input: Value) -> Result<T, CommandError> {
    let input = if input.is_null() { Value::Object(Default::default()) } else { input };
    let given = match &input {
        Value::Array(_) => "an array",
        Value::String(_) => "a string",
        Value::Number(_) => "a number",
        Value::Bool(_) => "a boolean",
        _ => "an object",
    };
    serde_path_to_error::deserialize(input).map_err(|e| {
        // serde alone names the problem but not the field; the path does
        let path = e.path().to_string();
        if path == "." && given != "an object" {
            return err(
                ErrorCode::InvalidInput,
                format!(
                    "The input of {command} is not valid: it must be a JSON object with the command's fields, not {given}. Its schema is in the resource logica://commands."
                ),
            );
        }
        let which = if path == "." { String::new() } else { format!("`{path}` is wrong: ") };
        err(
            ErrorCode::InvalidInput,
            format!(
                "The input of {command} is not valid: {which}{}. Its schema is in the resource logica://commands.",
                e.inner()
            ),
        )
    })
}

/// Serialises an output.
pub(crate) fn out<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// An invocation built from a serialisable input.
/// Whether `text` contains `needle` in any case; `needle` is lower case already. Text that is
/// all ASCII, as nearly every label is, is compared in place.
pub(crate) fn contains_lower(text: &str, needle: &str) -> bool {
    if !text.is_ascii() {
        return text.to_lowercase().contains(needle);
    }
    let Some((&first, rest)) = needle.as_bytes().split_first() else { return true };
    let text = text.as_bytes();
    text.iter().enumerate().any(|(i, b)| {
        b.to_ascii_lowercase() == first
            && text.get(i + 1..i + 1 + rest.len()).is_some_and(|w| w.eq_ignore_ascii_case(rest))
    })
}

/// The range a command works on, in a capture that may have dropped its oldest part (a ring
/// capture, ADR 0018): the kept part when `from` or `to` is absent. A range that ends where the
/// kept part begins is refused in plain words; one that starts before it is cut to start there,
/// and the third value says so, for the answer to carry. A capture that dropped nothing passes
/// through unchanged: `from` defaults to 0, `to` to the sample count.
pub(crate) fn kept_range(
    store: &logica_core::store::CaptureStore,
    from: Option<Sample>,
    to: Option<Sample>,
) -> Result<(Sample, Sample, Option<String>), CommandError> {
    let first = store.first_sample();
    if first > 0 && to.is_some_and(|t| t <= first) {
        return Err(err(
            ErrorCode::InvalidInput,
            format!(
                "That range was dropped: this capture keeps only its newest part, from sample {first} on."
            ),
        ));
    }
    let cut = first > 0 && from.is_some_and(|f| f < first);
    let note = cut.then(|| {
        format!(
            "This capture keeps only its newest part, so the range was cut to start at sample {first}, where the kept part begins."
        )
    });
    Ok((from.unwrap_or(0).max(first), to.unwrap_or_else(|| store.sample_count()), note))
}

pub(crate) fn inv<T: Serialize>(command: &str, input: &T) -> Invocation {
    Invocation { command: command.into(), input: out(input) }
}

/// Input of commands that take nothing.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

macro_rules! commands {
    ($( $name:literal : $input:ty => $output:ty = $handler:path ;)*) => {
        pub(crate) fn dispatch(e: &mut Engine, ctx: &Ctx, name: &str, input: Value) -> Result<Done, CommandError> {
            match name {
                $( $name => { let i: $input = parse(name, input)?; $handler(e, ctx, i) } )*
                _ => Err(err(ErrorCode::NotFound, format!("There is no command \"{name}\"."))),
            }
        }

        /// (name, input schema, output schema) of every command.
        pub fn schemas(g: &mut schemars::SchemaGenerator) -> Vec<(&'static str, schemars::Schema, schemars::Schema)> {
            vec![ $( ($name, g.subschema_for::<$input>(), g.subschema_for::<$output>()) ),* ]
        }

        /// Every command name in the table.
        pub fn names() -> Vec<&'static str> {
            vec![ $( $name ),* ]
        }
    };
}

commands! {
    "session.get": Nothing => SessionOut = session::get;
    "session.pauseAgents": PauseAgentsIn => PauseAgentsOut = session::pause_agents;
    "waveform.get": WaveformIn => WaveformOut = waveform::get;
    "file.open": FileOpenIn => CaptureOut = files::open;
    "file.save": FileSaveIn => FileSaveOut = files::save;
    "capture.close": CaptureRef => Nothing = files::close;
    "capture.rename": CaptureRenameIn => Nothing = files::rename;
    "capture.wholePackets": WholePacketsIn => Nothing = decoders::whole_packets;
    "device.list": Nothing => DeviceListOut = devices::list;
    "device.connect": DeviceRef => DeviceEntry = devices::connect;
    "device.disconnect": DeviceRef => Nothing = devices::disconnect;
    "device.configure": DeviceConfigureIn => Nothing = devices::configure;
    "device.checkInputs": DeviceRef => HeldInputs = held::check;
    "device.reload": DeviceRef => HeldInputs = held::reload;
    "output.set": OutputSetIn => Nothing = devices::set_output;
    "capture.start": CaptureStartIn => CaptureStartOut = devices::start;
    "capture.stop": DeviceRef => Nothing = devices::stop;
    "firmware.inspect": FirmwareIn => logica_device::FirmwarePlan = firmware::inspect;
    "firmware.update": FirmwareUpdateIn => FirmwareUpdateOut = firmware::update;
    "lease.take": DeviceRef => LeaseOut = devices::take;
    "lease.release": DeviceRef => LeaseOut = devices::release;
    "channel.rename": ChannelRenameIn => Nothing = edit::channel_rename;
    "channel.colour": ChannelColourIn => Nothing = edit::channel_colour;
    "channel.group": ChannelGroupIn => Nothing = edit::channel_group;
    "channel.hide": ChannelHideIn => Nothing = edit::channel_hide;
    "view.set": ViewSetIn => ViewOut = edit::view_set;
    "analysis.detect": DetectIn => logica_protocols::analyse::CaptureAnalysis = analysis::detect;
    "analysis.bytes": BytesIn => logica_protocols::bytes::ByteAnalysis = analysis::bytes;
    "measure.stats": MeasureStatsIn => MeasureStatsOut = analysis::stats;
    "measure.edges": MeasureEdgesIn => MeasureEdgesOut = analysis::edges;
    "measure.between": MeasureBetweenIn => MeasureBetweenOut = analysis::between;
    "decoder.add": DecoderAddIn => DecoderOut = decoders::add;
    "decoder.update": DecoderUpdateIn => DecoderUpdateOut = decoders::update;
    "decoder.remove": DecoderRef => Nothing = decoders::remove;
    "decoder.frames": DecoderFramesIn => DecoderFramesOut = decoders::frames;
    "decoder.stacks": DecoderRef => DecoderStacksOut = decoders::stacks;
    "analog.sources": Nothing => AnalogSourcesOut = analog::list_sources;
    "analog.add": AnalogAddIn => AnalogOut = analog::add;
    "analog.update": AnalogUpdateIn => AnalogOut = analog::update;
    "analog.remove": AnalogRef => Nothing = analog::remove;
    "analog.values": AnalogValuesIn => AnalogValuesOut = analog::values;
    "analog.at": AnalogAtIn => AnalogAtOut = analog::at;
    "analog.stats": AnalogStatsIn => AnalogStatsOut = analog::stats;
    "analog.export": AnalogExportIn => AnalogExportOut = export::export;
    "search.run": SearchIn => SearchOut = analysis::search;
    "marker.add": MarkerAddIn => MarkerOut = edit::marker_add;
    "marker.update": MarkerUpdateIn => MarkerOut = edit::marker_update;
    "marker.remove": MarkerRef => Nothing = edit::marker_remove;
    "protocol.list": Nothing => ProtocolListOut = analysis::protocol_list;
    "protocol.info": ProtocolRef => ProtocolInfoOut = analysis::protocol_info;
    "protocol.addCustom": AddCustomIn => ProtocolEntry = analysis::add_custom;
    "protocol.removeCustom": ProtocolRef => Nothing = analysis::remove_custom;
    "render": RenderIn => RenderOut = analysis::render;
    "history.list": HistoryListIn => HistoryListOut = session::history_list;
    "history.undo": HistoryPick => HistoryOut = session::history_pick;
    "history.redo": HistoryPick => HistoryOut = session::history_pick;
}

#[cfg(test)]
mod tests {
    use super::contains_lower;

    #[test]
    fn text_is_found_in_any_case() {
        for (text, needle, found) in [
            ("NACK", "nack", true),
            ("Write to 0x57", "0x57", true),
            ("Period 10 µs", "µs", true),
            ("ÄRGER", "ärger", true),
            ("abc", "abcd", false),
            ("abc", "", true),
            ("", "", true),
            ("", "a", false),
            ("aab", "ab", true),
            ("ACK", "ä", false),
        ] {
            assert_eq!(contains_lower(text, needle), found, "{text:?} contains {needle:?}");
            assert_eq!(text.to_lowercase().contains(needle), found, "the plain way, {text:?}");
        }
    }
}
