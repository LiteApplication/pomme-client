use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io};

use bytes::Bytes;
use tracing::Level;
use wasmtime::StoreContextMut;
use wasmtime::component::{HasData, Linker, Resource, ResourceTable};
use wasmtime_wasi::cli::{IsTerminal, StdoutStream, WasiCli, WasiCliView};
use wasmtime_wasi::clocks::{WasiClocks, WasiClocksView};
use wasmtime_wasi::filesystem::{
    Descriptor, WasiFilesystem, WasiFilesystemCtxView, WasiFilesystemView,
};
use wasmtime_wasi::p2::bindings::filesystem::types::ErrorCode as AsyncErrorCode;
use wasmtime_wasi::p2::bindings::sync::filesystem::types::{
    self as types, DescriptorFlags, ErrorCode, HostDescriptor, OpenFlags, PathFlags,
};
use wasmtime_wasi::p2::bindings::{cli, clocks, random, sync};
use wasmtime_wasi::p2::{DynOutputStream, FsResult, OutputStream, Pollable, StreamError};
use wasmtime_wasi::random::WasiRandom;
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView, async_trait};

use crate::gate::ModGate;
use crate::host::ModState;
use crate::imports;
use crate::manifest::Capability;
use crate::storage::Quota;

const FILESYSTEM_TYPES: &str = "wasi:filesystem/types@0.2.12";
const PICKED: &str = "/picked";
const MAX_PICKED_BYTES: u64 = 64 << 20;
const MAX_PICKED_ENTRIES: usize = 4096;
const MAX_PICKS: usize = 32;
const LOG_CHUNK_BYTES: usize = 64 << 10;
const LOG_LINE_BYTES: usize = 8 << 10;

pub(crate) struct ModWasi {
    ctx: WasiCtx,
    table: ResourceTable,
    quota: Arc<Quota>,
}

impl ModWasi {
    pub(crate) fn new(ctx: WasiCtx, quota: Arc<Quota>) -> Self {
        Self {
            ctx,
            table: ResourceTable::new(),
            quota,
        }
    }

    pub(crate) fn quota(&self) -> Arc<Quota> {
        Arc::clone(&self.quota)
    }

    pub(crate) fn set_ctx(&mut self, ctx: WasiCtx) {
        self.ctx = ctx;
    }
}

impl WasiView for ModState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi.ctx,
            table: &mut self.wasi.table,
        }
    }
}

/// What a mod's WASI context mounts: `/data` and `/world` read-write, `/mod`
/// read only, and, for a mod that may pick files, `/picked` read only. There
/// is no environment or stdin; stdout and stderr go to the log. A mod that
/// declares network capabilities gets sockets that the gate checks for every
/// address.
pub(crate) struct Mounts {
    pub(crate) id: String,
    pub(crate) data: PathBuf,
    pub(crate) package: PathBuf,
    pub(crate) world: Option<PathBuf>,
    pub(crate) picks: usize,
    pub(crate) staging: PathBuf,
    pub(crate) gate: ModGate,
}

#[derive(Default)]
struct CopyBudget {
    bytes: u64,
    entries: usize,
}

impl CopyBudget {
    fn take(&mut self, bytes: u64) -> wasmtime::Result<()> {
        self.entries += 1;
        self.bytes += bytes;
        if self.entries > MAX_PICKED_ENTRIES || self.bytes > MAX_PICKED_BYTES {
            wasmtime::bail!(
                "more than {MAX_PICKED_ENTRIES} entries or {MAX_PICKED_BYTES} bytes were picked"
            );
        }
        Ok(())
    }
}

fn copy_picked(from: &Path, to: &Path, budget: &mut CopyBudget) -> wasmtime::Result<()> {
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        budget.take(0)?;
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_picked(&entry.path(), &to.join(entry.file_name()), budget)?;
        }
    } else if kind.is_file() {
        budget.take(fs::metadata(from)?.len())?;
        fs::copy(from, to)?;
    }
    Ok(())
}

impl Mounts {
    /// Copies what the player picked under `/picked/<n>`, where the mod reads
    /// it: a file as `/picked/<n>/<name>`, a folder as `/picked/<n>`. The mod
    /// sees a snapshot, never the player's own files. Returns the path to open.
    pub(crate) fn pick(&mut self, path: &Path) -> wasmtime::Result<String> {
        if self.picks >= MAX_PICKS {
            wasmtime::bail!("the mod has already picked {MAX_PICKS} times");
        }
        let number = self.picks + 1;
        let dir = self.staging.join(number.to_string());
        let mut budget = CopyBudget::default();
        let copied = if path.is_dir() {
            copy_picked(path, &dir, &mut budget).map(|()| format!("/picked/{number}"))
        } else {
            path.file_name()
                .ok_or_else(|| wasmtime::format_err!("{} has no file name", path.display()))
                .and_then(|name| {
                    fs::create_dir_all(&dir)?;
                    copy_picked(path, &dir.join(name), &mut budget)?;
                    Ok(format!("/picked/{number}/{}", name.to_string_lossy()))
                })
        };
        match copied {
            Ok(opened) => {
                self.picks = number;
                Ok(opened)
            }
            Err(error) => {
                let _ = fs::remove_dir_all(&dir);
                Err(error)
            }
        }
    }

    /// Empties `/picked`.
    pub(crate) fn unpick_all(&mut self) {
        self.picks = 0;
        let Ok(entries) = fs::read_dir(&self.staging) else {
            return;
        };
        for entry in entries.flatten() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }

    pub(crate) fn build(&self) -> wasmtime::Result<WasiCtx> {
        let mut builder = WasiCtxBuilder::new();
        builder
            .allow_blocking_current_thread(true)
            .stdout(ModLog::new(&self.id))
            .stderr(ModLog::new(&self.id))
            .preopened_dir(&self.data, "/data", FsPerms::ReadWrite)?
            .preopened_dir(&self.package, "/mod", FsPerms::ReadOnly)?;
        if let Some(world) = &self.world {
            builder.preopened_dir(world, "/world", FsPerms::ReadWrite)?;
        }
        if self.gate.declares(Capability::FilesPick) {
            fs::create_dir_all(&self.staging)?;
            builder.preopened_dir(&self.staging, PICKED, FsPerms::ReadOnly)?;
        }
        if self.gate.declares_network() {
            let gate = self.gate.clone();
            builder
                .allow_tcp(true)
                .allow_udp(true)
                .allow_ip_name_lookup(self.gate.declares(Capability::NetworkHost))
                .socket_addr_check(move |addr, usage| {
                    let allowed = gate.socket_allowed(addr, usage);
                    Box::pin(async move { allowed })
                });
        }
        Ok(builder.build())
    }
}

struct TableData;

impl HasData for TableData {
    type Data<'a> = &'a mut ResourceTable;
}

/// Adds the WASI interfaces a mod needs, without sockets (see
/// `capabilities::add_to_linker`), and replaces the
/// filesystem calls that can grow a mod's data with ones that charge its quota.
pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let l = &mut *linker;
    wasmtime_wasi_io::bindings::wasi::io::error::add_to_linker::<ModState, TableData>(l, |s| {
        s.ctx().table
    })?;
    sync::io::poll::add_to_linker::<ModState, TableData>(l, |s| s.ctx().table)?;
    sync::io::streams::add_to_linker::<ModState, TableData>(l, |s| s.ctx().table)?;
    clocks::wall_clock::add_to_linker::<ModState, WasiClocks>(l, ModState::clocks)?;
    clocks::monotonic_clock::add_to_linker::<ModState, WasiClocks>(l, ModState::clocks)?;
    random::random::add_to_linker::<ModState, WasiRandom>(l, |s| s.ctx().ctx.random())?;
    random::insecure::add_to_linker::<ModState, WasiRandom>(l, |s| s.ctx().ctx.random())?;
    random::insecure_seed::add_to_linker::<ModState, WasiRandom>(l, |s| s.ctx().ctx.random())?;
    cli::exit::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::environment::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::stdin::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::stdout::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::stderr::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::terminal_input::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::terminal_output::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::terminal_stdin::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::terminal_stdout::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    cli::terminal_stderr::add_to_linker::<ModState, WasiCli>(l, ModState::cli)?;
    types::add_to_linker::<ModState, WasiFilesystem>(l, ModState::filesystem)?;
    sync::filesystem::preopens::add_to_linker::<ModState, WasiFilesystem>(l, ModState::filesystem)?;
    guard_filesystem(l)
}

fn guard_filesystem(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    linker.allow_shadowing(true);
    let mut fs = linker.instance(FILESYSTEM_TYPES)?;
    fs.func_wrap("[method]descriptor.write", write)?;
    fs.func_wrap("[method]descriptor.set-size", set_size)?;
    fs.func_wrap("[method]descriptor.open-at", open_at)?;
    fs.func_wrap(
        "[method]descriptor.create-directory-at",
        create_directory_at,
    )?;
    fs.func_wrap("[method]descriptor.write-via-stream", write_via_stream)?;
    fs.func_wrap("[method]descriptor.append-via-stream", append_via_stream)?;
    fs.func_wrap("[method]descriptor.symlink-at", symlink_at)?;
    fs.func_wrap("[method]descriptor.link-at", link_at)?;
    linker.allow_shadowing(false);
    Ok(())
}

type FsReturn<T> = wasmtime::Result<(Result<T, ErrorCode>,)>;

fn report<T>(result: FsResult<T>) -> FsReturn<T> {
    match result {
        Ok(value) => Ok((Ok(value),)),
        Err(error) => Ok((Err(error.downcast()?.into()),)),
    }
}

fn refuse_over_quota(within: bool) -> FsResult<()> {
    if within {
        Ok(())
    } else {
        Err(AsyncErrorCode::Quota.into())
    }
}

fn file_len(fs: &mut WasiFilesystemCtxView<'_>, fd: &Resource<Descriptor>) -> FsResult<u64> {
    Ok(HostDescriptor::stat(fs, Resource::new_borrow(fd.rep()))?.size)
}

fn write(
    mut cx: StoreContextMut<'_, ModState>,
    (fd, buffer, offset): (Resource<Descriptor>, Vec<u8>, u64),
) -> FsReturn<u64> {
    let quota = Arc::clone(&cx.data().wasi.quota);
    let mut fs = cx.data_mut().filesystem();
    report((|| {
        let end = offset.saturating_add(buffer.len() as u64);
        let growth = end.saturating_sub(file_len(&mut fs, &fd)?);
        refuse_over_quota(quota.charge_bytes(growth))?;
        HostDescriptor::write(&mut fs, fd, buffer, offset)
    })())
}

fn set_size(
    mut cx: StoreContextMut<'_, ModState>,
    (fd, size): (Resource<Descriptor>, u64),
) -> FsReturn<()> {
    let quota = Arc::clone(&cx.data().wasi.quota);
    let mut fs = cx.data_mut().filesystem();
    report((|| {
        let growth = size.saturating_sub(file_len(&mut fs, &fd)?);
        refuse_over_quota(quota.charge_bytes(growth))?;
        HostDescriptor::set_size(&mut fs, fd, size)
    })())
}

fn open_at(
    mut cx: StoreContextMut<'_, ModState>,
    (fd, path_flags, path, open_flags, flags): (
        Resource<Descriptor>,
        PathFlags,
        String,
        OpenFlags,
        DescriptorFlags,
    ),
) -> FsReturn<Resource<Descriptor>> {
    let quota = Arc::clone(&cx.data().wasi.quota);
    let mut fs = cx.data_mut().filesystem();
    report((|| {
        if open_flags.contains(OpenFlags::CREATE) {
            refuse_over_quota(quota.charge_entry())?;
        }
        HostDescriptor::open_at(&mut fs, fd, path_flags, path, open_flags, flags)
    })())
}

fn create_directory_at(
    mut cx: StoreContextMut<'_, ModState>,
    (fd, path): (Resource<Descriptor>, String),
) -> FsReturn<()> {
    let quota = Arc::clone(&cx.data().wasi.quota);
    let mut fs = cx.data_mut().filesystem();
    report((|| {
        refuse_over_quota(quota.charge_entry())?;
        HostDescriptor::create_directory_at(&mut fs, fd, path)
    })())
}

fn write_via_stream(
    mut cx: StoreContextMut<'_, ModState>,
    (fd, offset): (Resource<Descriptor>, u64),
) -> FsReturn<Resource<DynOutputStream>> {
    let quota = Arc::clone(&cx.data().wasi.quota);
    let mut fs = cx.data_mut().filesystem();
    report(guard_stream(&mut fs, &quota, fd, Some(offset)))
}

fn append_via_stream(
    mut cx: StoreContextMut<'_, ModState>,
    (fd,): (Resource<Descriptor>,),
) -> FsReturn<Resource<DynOutputStream>> {
    let quota = Arc::clone(&cx.data().wasi.quota);
    let mut fs = cx.data_mut().filesystem();
    report(guard_stream(&mut fs, &quota, fd, None))
}

fn symlink_at(
    _cx: StoreContextMut<'_, ModState>,
    _args: (Resource<Descriptor>, String, String),
) -> FsReturn<()> {
    Ok((Err(ErrorCode::NotPermitted),))
}

fn link_at(
    _cx: StoreContextMut<'_, ModState>,
    _args: (
        Resource<Descriptor>,
        PathFlags,
        String,
        Resource<Descriptor>,
        String,
    ),
) -> FsReturn<()> {
    Ok((Err(ErrorCode::NotPermitted),))
}

/// Wraps the stream a write or append opens so that each write is charged
/// before it reaches the file.
fn guard_stream(
    fs: &mut WasiFilesystemCtxView<'_>,
    quota: &Arc<Quota>,
    fd: Resource<Descriptor>,
    offset: Option<u64>,
) -> FsResult<Resource<DynOutputStream>> {
    let length = file_len(fs, &fd)?;
    let stream = match offset {
        Some(offset) => HostDescriptor::write_via_stream(fs, fd, offset)?,
        None => HostDescriptor::append_via_stream(fs, fd)?,
    };
    let inner = fs.table.delete(stream)?;
    let guarded: DynOutputStream = Box::new(QuotaStream {
        inner,
        quota: Arc::clone(quota),
        position: offset.unwrap_or(length),
        length,
    });
    Ok(fs.table.push(guarded)?)
}

struct QuotaStream {
    inner: DynOutputStream,
    quota: Arc<Quota>,
    position: u64,
    length: u64,
}

#[async_trait]
impl Pollable for QuotaStream {
    async fn ready(&mut self) {
        self.inner.ready().await;
    }
}

#[async_trait]
impl OutputStream for QuotaStream {
    fn write(&mut self, bytes: Bytes) -> Result<(), StreamError> {
        let end = self.position.saturating_add(bytes.len() as u64);
        if !self.quota.charge_bytes(end.saturating_sub(self.length)) {
            return Err(StreamError::LastOperationFailed(
                io::Error::new(io::ErrorKind::StorageFull, "mod data quota exceeded").into(),
            ));
        }
        self.inner.write(bytes)?;
        self.position = end;
        self.length = self.length.max(end);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), StreamError> {
        self.inner.flush()
    }

    fn check_write(&mut self) -> Result<usize, StreamError> {
        self.inner.check_write()
    }

    async fn cancel(&mut self) {
        self.inner.cancel().await;
    }
}

struct ModLog {
    id: Arc<str>,
}

impl ModLog {
    fn new(id: &str) -> Self {
        Self { id: id.into() }
    }
}

impl IsTerminal for ModLog {
    fn is_terminal(&self) -> bool {
        false
    }
}

impl StdoutStream for ModLog {
    fn async_stream(&self) -> Box<dyn tokio::io::AsyncWrite + Send + Sync> {
        Box::new(tokio::io::sink())
    }

    fn p2_stream(&self) -> Box<dyn OutputStream> {
        Box::new(LogLines {
            id: Arc::clone(&self.id),
            pending: Vec::new(),
        })
    }
}

struct LogLines {
    id: Arc<str>,
    pending: Vec<u8>,
}

impl LogLines {
    fn emit(&self, line: &[u8]) {
        imports::emit(&self.id, Level::INFO, &String::from_utf8_lossy(line));
    }

    fn emit_pending(&mut self) {
        if !self.pending.is_empty() {
            self.emit(&self.pending);
            self.pending.clear();
        }
    }
}

#[async_trait]
impl Pollable for LogLines {
    async fn ready(&mut self) {}
}

#[async_trait]
impl OutputStream for LogLines {
    fn write(&mut self, bytes: Bytes) -> Result<(), StreamError> {
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            self.pending.extend_from_slice(line);
            if self.pending.ends_with(b"\n") {
                self.pending.pop();
                self.emit_pending();
            } else if self.pending.len() >= LOG_LINE_BYTES {
                self.emit_pending();
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), StreamError> {
        self.emit_pending();
        Ok(())
    }

    fn check_write(&mut self) -> Result<usize, StreamError> {
        Ok(LOG_CHUNK_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate::Grants;

    fn mounts(root: &Path) -> Mounts {
        Mounts {
            id: "voice".to_owned(),
            data: root.join("data"),
            package: root.join("package"),
            world: None,
            picks: 0,
            staging: root.join("picked"),
            gate: Grants::default().gate("voice", None, &[Capability::FilesPick], false),
        }
    }

    #[test]
    fn a_picked_file_is_copied_beside_nothing_else_and_a_folder_with_its_tree() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir_all(source.join("sub")).unwrap();
        fs::write(source.join("sub/a.txt"), "a").unwrap();
        let mut mounts = mounts(dir.path());

        let opened = mounts.pick(&source.join("sub/a.txt")).unwrap();
        assert_eq!(opened, "/picked/1/a.txt");
        assert_eq!(
            fs::read_to_string(dir.path().join("picked/1/a.txt")).unwrap(),
            "a"
        );
        assert!(!dir.path().join("picked/1/sub").exists());

        assert_eq!(mounts.pick(&source).unwrap(), "/picked/2");
        assert_eq!(
            fs::read_to_string(dir.path().join("picked/2/sub/a.txt")).unwrap(),
            "a"
        );

        mounts.unpick_all();
        assert!(
            fs::read_dir(dir.path().join("picked"))
                .unwrap()
                .next()
                .is_none()
        );
        assert_eq!(mounts.pick(&source).unwrap(), "/picked/1");
    }

    #[test]
    fn a_pick_past_the_limits_is_refused_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("many");
        fs::create_dir_all(&big).unwrap();
        for n in 0..=MAX_PICKED_ENTRIES {
            fs::write(big.join(n.to_string()), "").unwrap();
        }
        let mut mounts = mounts(dir.path());
        assert!(mounts.pick(&big).is_err());
        assert!(!dir.path().join("picked/1").exists());
        assert_eq!(mounts.picks, 0);
    }

    #[test]
    fn symlinks_in_a_picked_folder_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(dir.path().join("secret.txt"), "secret").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), source.join("link")).unwrap();
        let mut mounts = mounts(dir.path());
        mounts.pick(&source).unwrap();
        assert!(!dir.path().join("picked/1/link").exists());
    }
}
