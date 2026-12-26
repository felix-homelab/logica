//! The test board's commands over its USB serial port. The port is opened as a file and set with
//! `stty`, so that no serial crate is needed; that is macOS and Linux.

use std::fs::File;
use std::io::{Read, Write};
use std::process::Command;
use std::time::{Duration, Instant};

/// The port as a file whose reads end after a second without data.
pub type Serial = File;

const PATIENCE: Duration = Duration::from_secs(6);

pub struct Board<P> {
    port: P,
    unread: Vec<u8>,
}

impl Board<Serial> {
    pub fn open(path: &str) -> Result<Self, String> {
        let cannot = |error: std::io::Error| format!("The board's port {path} cannot be used: {error}.");
        let port = File::options().read(true).write(true).open(path).map_err(cannot)?;
        // the settings last while the port is open, so it is the open file that stty gets
        let set = Command::new("stty")
            .args(["raw", "-echo", "min", "0", "time", "10"])
            .stdin(port.try_clone().map_err(cannot)?)
            .status()
            .map_err(cannot)?;
        if !set.success() {
            return Err(format!("stty could not set the board's port {path}."));
        }
        let mut board = Self::new(port);
        // what an earlier program left unread goes first
        board.send("PING")?;
        while !board.line()?.starts_with("OK PONG") {}
        Ok(board)
    }
}

impl<P: Read + Write> Board<P> {
    pub fn new(port: P) -> Self {
        Self { port, unread: Vec::new() }
    }

    pub fn send(&mut self, command: &str) -> Result<(), String> {
        self.write(format!("{command}\n").as_bytes())
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.port
            .write_all(bytes)
            .and_then(|()| self.port.flush())
            .map_err(|error| format!("The board does not take data: {error}."))
    }

    fn line(&mut self) -> Result<String, String> {
        let begun = Instant::now();
        loop {
            if let Some(end) = self.unread.iter().position(|&byte| byte == b'\n') {
                let line: Vec<u8> = self.unread.drain(..=end).collect();
                return Ok(String::from_utf8_lossy(&line).trim().to_string());
            }
            let mut bytes = [0; 256];
            match self.port.read(&mut bytes) {
                Ok(0) if begun.elapsed() > PATIENCE => return Err("The board does not answer.".into()),
                Ok(count) => self.unread.extend_from_slice(&bytes[..count]),
                Err(error) => return Err(format!("The board cannot be read: {error}.")),
            }
        }
    }

    /// The reply to the last command: an error unless it is `OK`.
    pub fn answer(&mut self) -> Result<String, String> {
        let line = self.line()?;
        if line.starts_with("OK") { Ok(line) } else { Err(format!("The board says: {line}")) }
    }

    pub fn ask(&mut self, command: &str) -> Result<String, String> {
        self.send(command)?;
        self.answer()
    }

    /// Hands over the steps of a signal, in blocks with a CRC-32 each.
    pub fn load(&mut self, words: &[u32]) -> Result<(), String> {
        let ready = self.ask(&format!("PLAY LOAD {}", words.len()))?;
        let block = ready
            .strip_prefix("OK PLAY READY ")
            .and_then(|size| size.parse::<usize>().ok())
            .filter(|&size| size >= 4)
            .ok_or_else(|| format!("The board answers PLAY LOAD with: {ready}"))?;
        for words in words.chunks(block / 4) {
            let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
            bytes.extend(crc32fast::hash(&bytes).to_le_bytes());
            self.write(&bytes)?;
            self.answer()?;
        }
        self.answer().map(|_| ())
    }
}
