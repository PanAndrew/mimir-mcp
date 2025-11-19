use anyhow::{Context, Result};

/// A bit-level reader for XOR-encoded chunk data
pub struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_pos: u8, // 0-7, position within current byte
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_pos: 0,
        }
    }

    /// Read a single bit
    pub fn read_bit(&mut self) -> Result<bool> {
        if self.byte_pos >= self.data.len() {
            anyhow::bail!("BitReader: end of data");
        }

        let byte = self.data[self.byte_pos];
        let bit = (byte >> (7 - self.bit_pos)) & 1;

        self.bit_pos += 1;
        if self.bit_pos == 8 {
            self.bit_pos = 0;
            self.byte_pos += 1;
        }

        Ok(bit == 1)
    }

    /// Read n bits as a u64
    pub fn read_bits(&mut self, n: u8) -> Result<u64> {
        if n > 64 {
            anyhow::bail!("Cannot read more than 64 bits at once");
        }

        let mut result: u64 = 0;
        for _ in 0..n {
            result = (result << 1) | (self.read_bit()? as u64);
        }

        Ok(result)
    }

    /// Read n bits as an i64 (signed)
    pub fn read_bits_signed(&mut self, n: u8) -> Result<i64> {
        let unsigned = self.read_bits(n)?;

        if n == 0 {
            return Ok(0);
        }

        // Check if the sign bit is set
        let sign_bit = 1u64 << (n - 1);
        if unsigned & sign_bit != 0 {
            // Negative number - sign extend
            let mask = !0u64 << n;
            Ok((unsigned | mask) as i64)
        } else {
            Ok(unsigned as i64)
        }
    }

    /// Read a full u64
    pub fn read_u64(&mut self) -> Result<u64> {
        self.read_bits(64)
    }

    /// Read a full i64
    pub fn read_i64(&mut self) -> Result<i64> {
        self.read_bits_signed(64)
    }

    /// Read a full f64
    pub fn read_f64(&mut self) -> Result<f64> {
        let bits = self.read_u64()?;
        Ok(f64::from_bits(bits))
    }
}

/// Decodes XOR-compressed chunk data
pub struct XorChunkDecoder<'a> {
    reader: BitReader<'a>,
    t: i64,         // Current timestamp
    v: f64,         // Current value
    t_delta: i64,   // Current timestamp delta
    leading: u8,    // Leading zeros from previous XOR
    trailing: u8,   // Trailing zeros from previous XOR
    num_samples: u16,
    samples_read: u16,
}

impl<'a> XorChunkDecoder<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self> {
        let mut reader = BitReader::new(data);

        // Read the first timestamp (64 bits)
        let t = reader.read_i64().context("Failed to read first timestamp")?;

        // Read the first value (64 bits)
        let v = reader.read_f64().context("Failed to read first value")?;

        // Read the number of samples (16 bits)
        let num_samples = reader.read_bits(16).context("Failed to read sample count")? as u16;

        Ok(Self {
            reader,
            t,
            v,
            t_delta: 0,
            leading: 0,
            trailing: 0,
            num_samples,
            samples_read: 1, // We've already read the first sample
        })
    }

    /// Get the first timestamp
    pub fn first_timestamp(&self) -> i64 {
        self.t
    }

    /// Get the first value
    pub fn first_value(&self) -> f64 {
        self.v
    }

    /// Get total number of samples
    pub fn num_samples(&self) -> u16 {
        self.num_samples
    }

    /// Decode the next timestamp using delta-of-delta encoding
    fn decode_timestamp(&mut self) -> Result<i64> {
        // Read control bits to determine the delta-of-delta encoding
        let dod = if !self.reader.read_bit()? {
            // '0' - delta-of-delta is 0
            0
        } else if !self.reader.read_bit()? {
            // '10' - delta-of-delta in 14 bits
            self.reader.read_bits_signed(14)?
        } else if !self.reader.read_bit()? {
            // '110' - delta-of-delta in 17 bits
            self.reader.read_bits_signed(17)?
        } else if !self.reader.read_bit()? {
            // '1110' - delta-of-delta in 20 bits
            self.reader.read_bits_signed(20)?
        } else {
            // '1111' - delta-of-delta in 64 bits
            self.reader.read_bits_signed(64)?
        };

        self.t_delta += dod;
        self.t += self.t_delta;

        Ok(self.t)
    }

    /// Decode the next value using XOR encoding
    fn decode_value(&mut self) -> Result<f64> {
        // Read control bit
        if !self.reader.read_bit()? {
            // '0' - value is identical to previous
            return Ok(self.v);
        }

        // Read second control bit
        if !self.reader.read_bit()? {
            // '10' - reuse leading/trailing from previous
            let meaningful_bits = 64 - self.leading - self.trailing;
            let xor_value = self.reader.read_bits(meaningful_bits)?;
            let xor_value = xor_value << self.trailing;

            let new_bits = self.v.to_bits() ^ xor_value;
            self.v = f64::from_bits(new_bits);
        } else {
            // '11' - read new leading and trailing
            self.leading = self.reader.read_bits(5)? as u8;
            let meaningful_bits = self.reader.read_bits(6)? as u8;

            if meaningful_bits == 0 {
                // Special case: 64 meaningful bits
                self.trailing = 0;
            } else {
                self.trailing = 64 - self.leading - meaningful_bits;
            }

            let xor_value = self.reader.read_bits(meaningful_bits)?;
            let xor_value = xor_value << self.trailing;

            let new_bits = self.v.to_bits() ^ xor_value;
            self.v = f64::from_bits(new_bits);
        }

        Ok(self.v)
    }

    /// Decode the next sample (timestamp and value)
    pub fn next(&mut self) -> Result<Option<(i64, f64)>> {
        if self.samples_read >= self.num_samples {
            return Ok(None);
        }

        let timestamp = self.decode_timestamp()?;
        let value = self.decode_value()?;

        self.samples_read += 1;

        Ok(Some((timestamp, value)))
    }

    /// Decode all remaining samples
    pub fn decode_all(&mut self) -> Result<Vec<(i64, f64)>> {
        let mut samples = Vec::with_capacity(self.num_samples as usize);

        // Add the first sample
        samples.push((self.t, self.v));

        // Decode remaining samples
        while let Some((t, v)) = self.next()? {
            samples.push((t, v));
        }

        Ok(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bit_reader() {
        let data = vec![0b10110010, 0b11001100];
        let mut reader = BitReader::new(&data);

        assert_eq!(reader.read_bit().unwrap(), true);
        assert_eq!(reader.read_bit().unwrap(), false);
        assert_eq!(reader.read_bit().unwrap(), true);
        assert_eq!(reader.read_bit().unwrap(), true);
        assert_eq!(reader.read_bits(4).unwrap(), 0b0010);
    }

    #[test]
    fn test_bit_reader_signed() {
        let data = vec![0xFF, 0xFF]; // All 1s
        let mut reader = BitReader::new(&data);

        // Read -1 as 8 bits
        assert_eq!(reader.read_bits_signed(8).unwrap(), -1);
    }
}
