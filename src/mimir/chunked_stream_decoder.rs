use crate::proto;
use anyhow::{Context, Result};
use prost::Message;

pub struct ChunkedStreamDecoder {
    buffer: Vec<u8>,
    read_offset: usize,
    buffer_capacity: usize,
}

impl ChunkedStreamDecoder {
    pub fn new(initial_capacity: usize) -> Self {
        Self {
            buffer: Vec::with_capacity(initial_capacity),
            read_offset: 0,
            buffer_capacity: initial_capacity,
        }
    }

    pub fn new_default() -> Self {
        Self::new(Self::default_buffer_capacity())
    }

    #[inline]
    fn default_buffer_capacity() -> usize {
        4 * 1024 * 1024
    }

    #[inline]
    pub fn add_bytes(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    pub fn try_parse_message(&mut self) -> Result<Option<proto::ChunkedReadResponse>> {
        let unread_slice = &self.buffer[self.read_offset..];

        match try_parse_one_message(unread_slice)? {
            Some((bytes_consumed, message)) => {
                self.read_offset += bytes_consumed;

                // Compact buffer when read_offset gets large to avoid unbounded growth
                if self.read_offset > self.buffer_capacity && self.read_offset > self.buffer.len() / 2 {
                    self.buffer.drain(..self.read_offset);
                    self.read_offset = 0;
                }

                Ok(Some(message))
            }
            None => Ok(None),
        }
    }

    pub fn unread_bytes(&self) -> usize {
        self.buffer.len() - self.read_offset
    }

    pub fn has_remaining_bytes(&self) -> bool {
        self.read_offset < self.buffer.len()
    }
}

#[inline]
fn try_parse_one_message(buffer: &[u8]) -> Result<Option<(usize, proto::ChunkedReadResponse)>> {
    let original_len = buffer.len();
    let mut cursor = buffer;

    // Need at least enough bytes for uvarint (minimum 1 byte) + CRC32 (4 bytes) + data
    if cursor.len() < 6 {
        return Ok(None);
    }

    // Read message length as uvarint
    let msg_len: usize = match rusty_chunkenc::uvarint::read_uvarint(cursor) {
        Ok((new_cursor, len)) => {
            cursor = new_cursor;
            len as usize
        }
        Err(_) => {
            return Ok(None);
        }
    };

    // Check if we have enough data for CRC32 + message
    if cursor.len() < 4 + msg_len {
        return Ok(None);
    }

    // Read CRC32 checksum
    let crc32_expected: u32 = match rusty_chunkenc::crc32c::read_crc32c(cursor) {
        Ok((new_cursor, crc)) => {
            cursor = new_cursor;
            crc
        }
        Err(e) => {
            return Err(anyhow::anyhow!("Failed to read CRC32: {}", e));
        }
    };

    // Read message data
    let msg_data = &cursor[..msg_len];
    cursor = &cursor[msg_len..];

    // Verify CRC32
    let crc32_actual = rusty_chunkenc::crc32c::compute_crc32c(msg_data);
    if crc32_actual != crc32_expected {
        return Err(anyhow::anyhow!("CRC32 verification failed: expected 0x{:08x}, got 0x{:08x}",
            crc32_expected, crc32_actual));
    }

    // Decode protobuf message
    let chunked_msg = proto::ChunkedReadResponse::decode(msg_data)
        .context("Failed to decode ChunkedReadResponse")?;

    let bytes_consumed = original_len - cursor.len();

    Ok(Some((bytes_consumed, chunked_msg)))
}

#[inline]
pub fn decode_xor_chunks_to_samples<'a, I>(chunks: I) -> Result<Vec<proto::Sample>>
where
    I: Iterator<Item = &'a proto::Chunk> + ExactSizeIterator,
{
    // Pre-allocate with estimate (120 samples max per XOR chunk)
    let estimated_samples = chunks.len() * 120;
    let mut all_samples = Vec::with_capacity(estimated_samples);

    for chunk in chunks {
        if chunk.r#type != proto::chunk::Encoding::Xor as i32 {
            continue;
        }

        let (_, xor_chunk) = rusty_chunkenc::xor::read_xor_chunk_data(chunk.data.as_ref())
            .map_err(|e| anyhow::anyhow!("Failed to parse XOR chunk data: {}", e))?;

        all_samples.extend(xor_chunk.samples().iter().map(|xor_sample| proto::Sample {
            value: xor_sample.value,
            timestamp: xor_sample.timestamp,
        }));
    }

    Ok(all_samples)
}