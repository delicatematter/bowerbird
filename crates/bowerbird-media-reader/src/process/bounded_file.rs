//! A video file read for its headers. Every size in a header comes from the file, so each
//! read is checked against the file's length and a budget before anything is allocated.

use std::io::{Read, Seek, SeekFrom};

use bowerbird_core::Size;

/// Most bytes one file may make Bowerbird read; a real head is kilobytes.
const BUDGET: u64 = 16_000_000;
/// Most element or box headers one file may make Bowerbird look at; a real head has tens.
const VISITS: u32 = 10_000;

pub(crate) struct BoundedFile<R> {
    inner: R,
    len: u64,
    budget: u64,
    visits: u32,
}

impl<R: Read + Seek> BoundedFile<R> {
    pub(crate) fn new(mut inner: R) -> std::io::Result<Self> {
        let len = inner.seek(SeekFrom::End(0))?;
        Ok(Self {
            inner,
            len,
            budget: BUDGET,
            visits: VISITS,
        })
    }

    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    /// `length` bytes from `at`; an error when the file ends first.
    pub(crate) fn read(&mut self, at: u64, length: u64) -> Result<Vec<u8>, String> {
        if at.checked_add(length).is_none_or(|end| end > self.len) {
            return Err(format!(
                "cut short: {length} bytes at {at} in a file of {}",
                self.len
            ));
        }
        if length > self.budget {
            return Err(format!(
                "headers larger than the {} read",
                Size::from_bytes(BUDGET)
            ));
        }
        self.budget -= length;
        let mut bytes = vec![0; usize::try_from(length).map_err(|e| e.to_string())?];
        self.inner
            .seek(SeekFrom::Start(at))
            .and_then(|_| self.inner.read_exact(&mut bytes))
            .map_err(|error| error.to_string())?;
        Ok(bytes)
    }

    /// An element or box header at `at`: up to `length` bytes, fewer at the end of the file.
    pub(crate) fn header(&mut self, at: u64, length: u64) -> Result<Vec<u8>, String> {
        self.visits = self
            .visits
            .checked_sub(1)
            .ok_or(format!("more than {VISITS} headers"))?;
        self.read(at, length.min(self.len.saturating_sub(at)))
    }
}
