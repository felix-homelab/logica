//! Opening, saving, closing and renaming captures.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use logica_core::io::RandomAccess;
use logica_core::lacap;
use logica_formats::fs::StdFile;
use logica_formats::{self as import, StoreTarget};

use crate::contract::{CommandError, ErrorCode};
use crate::engine::{Ctx, Done, Engine, err};
use crate::state::{Capture, CaptureSummary, SavedSession};

use super::{Nothing, inv, out};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileOpenIn {
    /// A path on the machine running the engine.
    pub path: String,
    /// The capture id to use (redo uses the id it had); a new one when absent.
    pub id: Option<String>,
    /// The tab title; the file name when absent.
    pub title: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CaptureOut {
    pub capture: CaptureSummary,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureRef {
    pub capture: String,
    /// The capture whose tab comes to the front after closing, if it is open: what the undo of
    /// an open uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Lacap,
    Demo,
    Sr,
    Vcd,
}

fn io_err(path: &Path, e: &std::io::Error) -> CommandError {
    let code = if e.kind() == std::io::ErrorKind::NotFound { ErrorCode::NotFound } else { ErrorCode::Failed };
    err(code, format!("{} could not be opened: {e}.", path.display()))
}

/// The format from the extension, or else from the first bytes.
fn format_of(path: &Path, file: &dyn RandomAccess) -> Result<Format, CommandError> {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("lacap") => return Ok(Format::Lacap),
        Some("demo") => return Ok(Format::Demo),
        Some("sr") => return Ok(Format::Sr),
        Some("vcd") => return Ok(Format::Vcd),
        _ => {}
    }
    let mut head = [0u8; 8];
    let n = usize::try_from(file.size().unwrap_or(0).min(8)).unwrap_or(0);
    file.read_exact_at(0, &mut head[..n]).map_err(|e| io_err(path, &e))?;
    if head.starts_with(lacap::MAGIC) {
        Ok(Format::Lacap)
    } else if head.starts_with(b"PK") {
        // a ZIP: a .demo has channel.ini, an .sr has version
        let zip = import::zip::ZipArchive::open(file, "a capture")
            .map_err(|e| err(ErrorCode::InvalidInput, e.to_string()))?;
        if zip.entry("channel.ini").is_some() { Ok(Format::Demo) } else { Ok(Format::Sr) }
    } else if head.iter().take(n).find(|b| !b.is_ascii_whitespace()) == Some(&b'$') {
        Ok(Format::Vcd)
    } else {
        Err(err(
            ErrorCode::InvalidInput,
            format!(
                "{} is not a capture format this version reads (.lacap, FNIRSI .demo, sigrok .sr, VCD). CSV and raw binary are not read.",
                path.display()
            ),
        ))
    }
}

pub(crate) fn open(e: &mut Engine, _: &Ctx, i: FileOpenIn) -> Result<Done, CommandError> {
    let path = PathBuf::from(&i.path);
    let was_active = e.active.clone();
    let id = match &i.id {
        Some(id) if e.captures.contains_key(id) => {
            return Err(err(
                ErrorCode::InvalidInput,
                format!("A capture with the id \"{id}\" is already open."),
            ));
        }
        Some(id) => {
            e.reserve_id(id);
            id.clone()
        }
        None => e.new_id("c"),
    };
    let name = path.file_name().map_or_else(|| i.path.clone(), |n| n.to_string_lossy().into_owned());
    // a blank title is no title, as capture.rename says
    let title = i.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| name.clone());
    let source = StdFile::open(&path).map_err(|x| io_err(&path, &x))?;
    let format = format_of(&path, &source)?;
    let budget = e.cfg.cache_budget;
    let (store, mut meta, session, backed) = if format == Format::Lacap {
        drop(source);
        // read-write, so saving appends in place (`docs/formats/README.md`); read-only if that is not allowed
        let file: Arc<dyn RandomAccess> = match StdFile::open_rw(&path) {
            Ok(f) => Arc::new(f),
            Err(_) => Arc::new(StdFile::open(&path).map_err(|x| io_err(&path, &x))?),
        };
        let o = lacap::open(file, budget).map_err(|x| err(ErrorCode::InvalidInput, x.to_string()))?;
        leave_to_person(e, &path);
        let session: SavedSession = serde_json::from_value(o.session).unwrap_or_default();
        (o.store, o.meta, session, true)
    } else {
        let target = match &e.cfg.data_dir {
            Some(dir) => {
                let work = dir.join(format!("{id}.lacap"));
                if e.leftovers.contains(&id) {
                    return Err(err(
                        ErrorCode::InvalidInput,
                        format!(
                            "An earlier run left {} behind, which this would empty. Choose another id than \"{id}\", or none.",
                            work.display()
                        ),
                    ));
                }
                // the working folder may not exist yet (a first start)
                std::fs::create_dir_all(dir).map_err(|x| io_err(dir, &x))?;
                let f = StdFile::create(&work).map_err(|x| io_err(&work, &x))?;
                // an id a client chose can be a path, which may lead out of the folder
                if Path::new(&id).file_name() == Some(id.as_ref()) {
                    e.working.insert(id.clone());
                }
                StoreTarget { backing: Arc::new(f), cache_budget: budget }
            }
            None => StoreTarget { backing: Arc::new(logica_core::io::MemFile::new()), cache_budget: budget },
        };
        let importer = match format {
            Format::Demo => import::demo::import,
            Format::Sr => import::sr::import,
            _ => import::vcd::import,
        };
        let imp = importer(&source, &name, &target, &mut |_, _| {});
        drop(target);
        if imp.is_err() {
            remove_working(e, &id);
        }
        let imp = imp.map_err(|x| err(ErrorCode::InvalidInput, x.to_string()))?;
        (imp.store, imp.meta, SavedSession::default(), false)
    };
    meta.id = id.clone();
    meta.title = title.clone();
    e.add_capture(id.clone(), meta, store, Some(path.clone()), backed);
    // before the decoders, which start by it
    let c = e.capture_mut(&id)?;
    let kept = c.store.first_sample()..c.store.sample_count();
    c.whole_packets = session.whole_packets.filter(|_| kept.start > 0);
    for s in c.whole_packets.iter_mut().flat_map(|w| &mut w.starts) {
        s.at = s.at.filter(|at| kept.contains(at));
    }
    // restore what was saved with the capture: a stacked decoder after the one it reads (one
    // whose decoder is not there fails below, with a note)
    let mut saved = session.decoders;
    let mut order: Vec<String> = Vec::new();
    loop {
        let ready = |cfg: &crate::state::DecoderConfig| cfg.input.as_ref().is_none_or(|i| order.contains(i));
        let next: Vec<String> = saved
            .iter()
            .filter(|(k, cfg)| !order.contains(k) && ready(cfg))
            .map(|(k, _)| k.clone())
            .collect();
        if next.is_empty() {
            break;
        }
        order.extend(next);
    }
    order.extend(saved.keys().filter(|k| !order.contains(k)).cloned().collect::<Vec<_>>());
    for did in order {
        let Some(cfg) = saved.remove(&did) else { continue };
        e.reserve_id(&did);
        let result = match super::decoders::run_decode(e, &id, &cfg) {
            Ok(r) => r,
            Err(x) => {
                let c = e.capture_mut(&id)?;
                c.meta.notes.push(logica_core::capture::Note {
                    level: logica_core::capture::NoteLevel::Warning,
                    message: format!("The saved decoder {did} could not be restored: {}", x.message),
                });
                continue;
            }
        };
        let d = super::decoders::decoder(e, &id, cfg, result);
        e.capture_mut(&id)?.decoders.insert(did, d);
    }
    for (aid, cfg) in session.analog {
        e.reserve_id(&aid);
        let made = e.capture(&id).map(|c| super::analog::computed(c, cfg, &e.allowance(c)))?;
        let c = e.capture_mut(&id)?;
        match made {
            Ok(a) => {
                c.analog.insert(aid, a);
            }
            Err(x) => c.meta.notes.push(logica_core::capture::Note {
                level: logica_core::capture::NoteLevel::Warning,
                message: format!("The saved virtual analog channel {aid} could not be restored: {x}"),
            }),
        }
    }
    e.refresh_math(&id);
    let c = e.capture_mut(&id)?;
    for m in session.markers {
        c.markers.insert(m.id.clone(), m);
    }
    c.groups = session.groups;
    c.hidden = session.hidden.into_iter().collect();
    for m in c.markers.keys().cloned().collect::<Vec<_>>() {
        e.reserve_id(&m);
    }
    let summary = CaptureSummary::of(&id, e.capture(&id)?);
    let canonical = FileOpenIn { path: i.path.clone(), id: Some(id.clone()), title: Some(title) };
    Ok(Done::edit(
        out(&CaptureOut { capture: summary }),
        inv("capture.close", &CaptureRef { capture: id, front: was_active }),
        format!("opened {name}"),
    )
    .canonical(out(&canonical)))
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileSaveIn {
    pub capture: String,
    /// Where to save; a path ending in .lacap. Without it, the .lacap the capture came from.
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct FileSaveOut {
    pub path: String,
    pub bytes: u64,
}

/// What a saved capture holds besides its data.
fn saved_session(c: &Capture) -> serde_json::Value {
    out(&SavedSession {
        decoders: c.decoders.iter().map(|(id, d)| (id.clone(), d.config.clone())).collect(),
        analog: c.analog.iter().map(|(id, a)| (id.clone(), a.config.clone())).collect(),
        markers: c.markers.values().cloned().collect(),
        groups: c.groups.clone(),
        hidden: c.hidden.iter().copied().collect(),
        whole_packets: c.whole_packets.clone(),
    })
}

/// A file name in `dir` from a title that is not taken yet: a later start counts its captures
/// from 1 again.
fn free_name(dir: &Path, title: &str) -> PathBuf {
    let name: String = title
        .chars()
        .map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '-' } else { c })
        .take(60)
        .collect();
    let name = name.trim().trim_matches('.');
    let name = if name.is_empty() { "Capture" } else { name };
    let mut path = dir.join(format!("{name}.lacap"));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = dir.join(format!("{name} ({n}).lacap"));
    }
    path
}

/// Removes what a copy that was cut off left in `kept`: only files under the name we give an
/// unfinished one.
pub(crate) fn clear_unfinished(kept: &Path) {
    for entry in std::fs::read_dir(kept).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(".keeping-") && name.ends_with(".partial") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Saves a capture into `dir` because the program quits. Its working file is completed and moved
/// there, which writes little however long the capture is. A ring capture's working file is
/// several files, so it is copied, under another name until the copy is complete. A note beside
/// the file, `<name>.unlisted`, tells the app that it has yet to list it under Recent.
pub(crate) fn keep(e: &mut Engine, capture: &str, dir: &Path) -> Result<PathBuf, String> {
    let c = e.captures.get(capture).ok_or_else(|| format!("{capture} is gone, so it was not kept."))?;
    let fail = |why: String| format!("{} could not be kept: {why}", c.meta.title);
    if !c.store.is_finished() {
        return Err(fail("its data was not completed.".into()));
    }
    let work = e.cfg.data_dir.as_ref().map(|d| d.join(format!("{capture}.lacap")));
    let work = work.ok_or_else(|| fail("there is no working folder.".into()))?;
    std::fs::create_dir_all(dir).map_err(|x| fail(x.to_string()))?;
    let target = free_name(dir, &c.meta.title);
    let file = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let note = dir.join(format!("{file}.unlisted"));
    let session = saved_session(c);
    let (complete, partial) = if e.rings.contains(capture) {
        let partial = dir.join(format!(".keeping-{file}.partial"));
        let f = StdFile::create(&partial).map_err(|x| fail(x.to_string()))?;
        if let Err(x) = lacap::save_as(&c.store, &c.meta, &session, &f) {
            drop(f);
            let _ = std::fs::remove_file(&partial);
            return Err(fail(x.to_string()));
        }
        (partial.clone(), Some(partial))
    } else {
        lacap::save(&c.store, &c.meta, &session).map_err(|x| fail(x.to_string()))?;
        (work.clone(), None)
    };
    // the note first: the file is never there without it
    let moved = std::fs::write(&note, b"").and_then(|()| std::fs::rename(&complete, &target));
    if let Err(x) = moved {
        let _ = std::fs::remove_file(&note);
        if let Some(partial) = partial {
            let _ = std::fs::remove_file(partial);
        }
        return Err(fail(x.to_string()));
    }
    if e.rings.contains(capture) {
        // kept as a copy: its working files, as large as the copy, have done their work
        remove_segments(&work);
    }
    Ok(target)
}

/// Removes the working file of `capture`, which is gone: closing cannot be undone, and no later
/// start offers the file. Only one this engine made and nobody was given since; a file that was
/// opened or saved to is the person's. One that cannot be removed stays, as the capture is closed
/// either way.
pub(crate) fn remove_working(e: &mut Engine, capture: &str) {
    let ring = e.rings.remove(capture);
    if !e.working.remove(capture) {
        return;
    }
    let Some(work) = e.cfg.data_dir.as_ref().map(|d| d.join(format!("{capture}.lacap"))) else { return };
    if ring {
        remove_segments(&work);
    } else {
        let _ = std::fs::remove_file(work);
    }
}

/// The person opened `path`: should it be the working file of an open capture, it stays when that
/// one closes.
fn leave_to_person(e: &mut Engine, path: &Path) {
    if let Some(dir) = &e.cfg.data_dir {
        e.working.retain(|id| !same_file(&dir.join(format!("{id}.lacap")), path));
    }
}

/// Removes a ring capture's working file and its segments, `c1.lacap`, `c1.lacap.1` and on.
fn remove_segments(work: &Path) {
    for segment in segments(work) {
        let _ = std::fs::remove_file(segment);
    }
    let _ = std::fs::remove_file(work);
}

/// The segments beside a ring capture's working file.
fn segments(work: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(name)) = (work.parent(), work.file_name()) else { return Vec::new() };
    let prefix = format!("{}.", name.to_string_lossy());
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    files
        .filter(|f| {
            f.file_name()
                .to_str()
                .and_then(|n| n.strip_prefix(&prefix))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|f| f.path())
        .collect()
}

/// Refuses to write `saving` to `target` when an open capture reads its data from that file:
/// creating it would empty it.
pub(crate) fn refuse_open_data(e: &Engine, saving: &str, target: &Path) -> Result<(), CommandError> {
    let shown = target.display();
    for (id, c) in &e.captures {
        if c.reads.as_ref().is_some_and(|p| same_file(p, target)) {
            return Err(err(
                ErrorCode::InvalidInput,
                format!(
                    "{shown} is open as {} ({id}), which reads its data from it, so writing there would destroy \
                     that capture. Choose another name, or close {id} first.",
                    c.meta.title
                ),
            ));
        }
    }
    let Some(dir) = &e.cfg.data_dir else { return Ok(()) };
    // one that waits for its device's first data is not in the session yet, and has its file
    let running = e.running.iter().map(|r| &r.capture).filter(|id| !e.captures.contains_key(*id));
    let read = e.captures.iter().filter(|(_, c)| c.reads.is_none()).map(|(id, _)| id).chain(running);
    for id in read {
        let work = dir.join(format!("{id}.lacap"));
        let hit = same_file(&work, target)
            || (e.rings.contains(id) && segments(&work).iter().any(|s| same_file(s, target)));
        if hit {
            let whose = if id == saving { "this capture".into() } else { format!("the open capture {id}") };
            return Err(err(
                ErrorCode::InvalidInput,
                format!(
                    "{shown} is the file Logica keeps the data of {whose} in while it is open, so writing there \
                     would destroy it. Choose another name or folder."
                ),
            ));
        }
    }
    Ok(())
}

pub(crate) fn save(e: &mut Engine, _: &Ctx, i: FileSaveIn) -> Result<Done, CommandError> {
    let c = e.capture(&i.capture)?;
    if c.meta.state == logica_core::capture::CaptureState::Capturing {
        return Err(err(
            ErrorCode::Busy,
            "This capture is still running; stop it with capture.stop, then save it.",
        ));
    }
    if !c.store.is_finished() {
        return Err(err(
            ErrorCode::Failed,
            "This capture ended without its data being completed, so it cannot be saved; its notes say why.",
        ));
    }
    let target = match (&i.path, &c.path) {
        (Some(p), _) => PathBuf::from(p),
        // opened from there, or saved there before with "save as"
        (None, Some(p))
            if p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("lacap")) =>
        {
            p.clone()
        }
        _ => return Err(err(ErrorCode::InvalidInput, "Choose where to save: a path ending in .lacap.")),
    };
    if target.extension().and_then(|x| x.to_str()).map(str::to_ascii_lowercase).as_deref() != Some("lacap") {
        return Err(err(
            ErrorCode::InvalidInput,
            "Captures are saved as .lacap; exporting to .sr, VCD or CSV comes in milestone M5.",
        ));
    }
    // the file it reads gets what is new, also when it was saved as another one since
    let same = c.reads.as_ref().is_some_and(|p| same_file(p, &target));
    let named = c.path.as_ref().is_some_and(|p| same_file(p, &target));
    if !same {
        refuse_open_data(e, &i.capture, &target)?;
    }
    let session = saved_session(c);
    let fail = |x: lacap::LacapError| {
        err(ErrorCode::Failed, format!("{} could not be saved: {x}", target.display()))
    };
    if same {
        lacap::save(&c.store, &c.meta, &session).map_err(fail)?;
    } else {
        let f = StdFile::create(&target).map_err(|x| io_err(&target, &x))?;
        if let Err(x) = lacap::save_as(&c.store, &c.meta, &session, &f) {
            // an incomplete copy is no capture: leave no file behind
            drop(f);
            let _ = std::fs::remove_file(&target);
            return Err(fail(x));
        }
    }
    let bytes = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    let title = c.meta.title.clone();
    // a title that was only the file's name follows a Save as; a title the person gave stays
    let old_name = c.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    let title_follows_file = old_name.as_deref() == Some(title.as_str());
    let c = e.capture_mut(&i.capture)?;
    c.unsaved = false;
    if !named {
        c.path = Some(target.clone());
        if title_follows_file && let Some(name) = target.file_name() {
            c.meta.title = name.to_string_lossy().into_owned();
        }
    }
    let shown = target.display().to_string();
    Ok(Done::never(out(&FileSaveOut { path: shown.clone(), bytes }), format!("saved {title} to {shown}")))
}

/// Whether both paths lead to one file, through links and in another spelling too. A hard link is
/// seen where the system tells files apart by number.
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
        use std::os::unix::fs::MetadataExt;
        return (x.dev(), x.ino()) == (y.dev(), y.ino());
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

pub(crate) fn close(e: &mut Engine, ctx: &Ctx, i: CaptureRef) -> Result<Done, CommandError> {
    let title = e.capture(&i.capture)?.meta.title.clone();
    // closing a running capture stops it, which needs the device's lease
    if let Some(r) = e.running.iter().find(|r| r.capture == i.capture) {
        let held = r.devices.iter().find(|d| e.leases.get(*d).is_some_and(|h| *h != ctx.actor));
        let device = held.cloned().unwrap_or_default();
        match held.and(e.leases.get(&device)) {
            Some(h) if *h != ctx.actor && ctx.actor != crate::contract::Actor::User => {
                return Err(err(
                    ErrorCode::Busy,
                    format!(
                        "{title} is still being captured from {device}, which someone else holds; ask the person to stop it."
                    ),
                ));
            }
            _ => e.stop_capture_of(&i.capture),
        }
    }
    // the capture first, as it holds the file open
    drop(e.captures.remove(&i.capture));
    remove_working(e, &i.capture);
    if let Some(f) = i.front.filter(|f| e.captures.contains_key(f)) {
        e.active = Some(f);
    } else if e.active.as_deref() == Some(&i.capture) {
        e.active = e.captures.keys().next().cloned();
    }
    Ok(Done::never(out(&Nothing {}), format!("closed {title}")))
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureRenameIn {
    pub capture: String,
    pub title: String,
}

pub(crate) fn rename(e: &mut Engine, _: &Ctx, i: CaptureRenameIn) -> Result<Done, CommandError> {
    if i.title.trim().is_empty() {
        return Err(err(ErrorCode::InvalidInput, "A capture needs a title."));
    }
    let c = e.capture_mut(&i.capture)?;
    let old = std::mem::replace(&mut c.meta.title, i.title.clone());
    let back = CaptureRenameIn { capture: i.capture, title: old.clone() };
    Ok(Done::edit(out(&Nothing {}), inv("capture.rename", &back), format!("renamed {old} to {}", i.title)))
}
