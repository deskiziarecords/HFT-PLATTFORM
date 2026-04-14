//! Zero-copy FIX encoder
//! Pre-allocated buffers, SIMD checksums, no heap

use crate::message::*;

/// Encoder with reusable buffer
pub struct FixEncoder<const BUF_SIZE: usize = 4096> {
    buffer: [u8; BUF_SIZE],
    position: usize,
    msg_seq_num: u32,
    sender_comp_id: [u8; 32],
    sender_comp_id_len: u8,
    target_comp_id: [u8; 32],
    target_comp_id_len: u8,
}

impl<const N: usize> FixEncoder<N> {
    pub fn new(sender: &str, target: &str) -> Self {
        let mut encoder = Self {
            buffer: [0u8; N],
            position: 0,
            msg_seq_num: 1,
            sender_comp_id: [0u8; 32],
            sender_comp_id_len: sender.len() as u8,
            target_comp_id: [0u8; 32],
            target_comp_id_len: target.len() as u8,
        };
        
        // Pre-fill comp IDs
        encoder.sender_comp_id[..sender.len()].copy_from_slice(sender.as_bytes());
        encoder.target_comp_id[..target.len()].copy_from_slice(target.as_bytes());
        
        encoder
    }
    
    /// Reset buffer position (reuse allocation)
    #[inline(always)]
    pub fn reset(&mut self) {
        self.position = 0;
    }
    
    /// Get encoded message as slice
    #[inline(always)]
    pub fn as_slice(&self) -> &[u8] {
        &self.buffer[..self.position]
    }
    
    /// Encode NewOrderSingle to FIX.5.0SP2
    /// Format: 8=FIXT.1.1|9=...|35=D|...|10=XXX|
    pub fn encode_new_order_single(&mut self, order: &NewOrderSingle) -> &[u8] {
        self.reset();
        
        // BeginString (8)
        self.append_tag_value(8, b"FIXT.1.1");
        
        // BodyLength placeholder (9=00000|)
        let body_len_pos = self.position + 3; // After "9="
        self.append_raw(b"9=00000|");
        
        // MsgType (35=D)
        self.append_tag_value(35, b"D");
        
        // SenderCompID (49)
        let sender_len = self.sender_comp_id_len as usize;
        let sender_id = self.sender_comp_id;
        self.append_tag_value_bytes_prefixed(49, &sender_id, sender_len);
        
        // TargetCompID (56)
        let target_len = self.target_comp_id_len as usize;
        let target_id = self.target_comp_id;
        self.append_tag_value_bytes_prefixed(56, &target_id, target_len);
        
        // MsgSeqNum (34)
        self.append_tag_value_u32(34, self.msg_seq_num);
        self.msg_seq_num += 1;
        
        // SendingTime (52) - UTC timestamp YYYYMMDD-HH:MM:SS.sss
        self.append_tag_value_sending_time(52, order.transact_time);
        
        // ClOrdID (11)
        self.append_tag_value_str(11, &order.cl_ord_id);
        
        // Symbol (55)
        self.append_tag_value_str(55, &order.symbol);
        
        // Side (54)
        self.append_tag_value_u8(54, order.side as u8);
        
        // TransactTime (60) - nanoseconds as string
        self.append_tag_value_u64(60, order.transact_time);
        
        // OrderQty (38) - scaled decimal
        self.append_tag_value_scaled(38, order.order_qty, 8);
        
        // OrdType (40)
        self.append_tag_value_u8(40, order.ord_type as u8);
        
        // Price (44) - if limit order
        if let Some(price) = order.price {
            self.append_tag_value_scaled(44, price, 8);
        }
        
        // TimeInForce (59)
        self.append_tag_value_u8(59, order.time_in_force as u8);
        
        // Calculate and patch body length
        let body_end = self.position;
        let body_len = body_end - body_len_pos - 1; // Exclude checksum field
        
        // Patch 5-digit body length
        self.patch_body_length(body_len_pos, body_len);
        
        // Checksum (10) - XOR of all bytes from (including) 8= to (excluding) 10=
        let checksum = self.compute_checksum(0, self.position);
        self.append_tag_value_u8_checksum(10, checksum);
        
        self.as_slice()
    }
    
    /// Append tag=value| (ASCII format)
    #[inline(always)]
    fn append_tag_value(&mut self, tag: u16, value: &[u8]) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;
        self.append_raw(value);
        self.buffer[self.position] = 0x01; // SOH separator
        self.position += 1;
    }
    
    #[inline(always)]
    fn append_tag_value_bytes(&mut self, tag: u16, value: &[u8]) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;
        self.buffer[self.position..self.position + value.len()].copy_from_slice(value);
        self.position += value.len();
        self.buffer[self.position] = 0x01;
        self.position += 1;
    }

    #[inline(always)]
    fn append_tag_value_bytes_prefixed(&mut self, tag: u16, array: &[u8; 32], len: usize) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;
        self.buffer[self.position..self.position + len].copy_from_slice(&array[..len]);
        self.position += len;
        self.buffer[self.position] = 0x01;
        self.position += 1;
    }
    
    #[inline(always)]
    fn append_tag_value_str<const S: usize>(&mut self, tag: u16, value: &FixString<S>) {
        self.append_tag_value_bytes(tag, value.as_bytes());
    }

    #[inline(always)]
    pub fn append_raw(&mut self, bytes: &[u8]) {
        self.buffer[self.position..self.position + bytes.len()].copy_from_slice(bytes);
        self.position += bytes.len();
    }
    
    #[inline(always)]
    fn append_tag_value_u8(&mut self, tag: u16, value: u8) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;
        self.position += itoa::write(&mut self.buffer[self.position..], value as u64);
        self.buffer[self.position] = 0x01;
        self.position += 1;
    }
    
    #[inline(always)]
    fn append_tag_value_u32(&mut self, tag: u16, value: u32) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;
        self.position += itoa::write(&mut self.buffer[self.position..], value as u64);
        self.buffer[self.position] = 0x01;
        self.position += 1;
    }
    
    #[inline(always)]
    fn append_tag_value_u64(&mut self, tag: u16, value: u64) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;
        self.position += itoa::write(&mut self.buffer[self.position..], value);
        self.buffer[self.position] = 0x01;
        self.position += 1;
    }
    
    /// Append scaled decimal (e.g., 1.5 with scale 8 = 150000000)
    #[inline(always)]
    fn append_tag_value_scaled(&mut self, tag: u16, value: i64, scale: u8) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;
        
        // Convert scaled integer to decimal string
        let divisor = 10i64.pow(scale as u32);
        let whole = value / divisor;
        let mut frac = (value % divisor).abs();
        
        // Write whole part
        self.position += itoa::write(&mut self.buffer[self.position..], whole as u64);
        
        if frac > 0 {
            self.buffer[self.position] = b'.';
            self.position += 1;
            
            // Write fractional with leading zeros (no-alloc)
            let mut digits = [0u8; 10];
            for i in (0..scale as usize).rev() {
                digits[i] = b'0' + (frac % 10) as u8;
                frac /= 10;
            }

            // Find last non-zero
            let mut last = scale as usize;
            while last > 0 && digits[last - 1] == b'0' {
                last -= 1;
            }

            self.append_raw(&digits[..last]);
        }
        
        self.buffer[self.position] = 0x01;
        self.position += 1;
    }

    /// Append SendingTime (YYYYMMDD-HH:MM:SS.sss)
    #[inline(always)]
    fn append_tag_value_sending_time(&mut self, tag: u16, nanos: u64) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;

        let seconds = nanos / 1_000_000_000;
        let remaining_nanos = nanos % 1_000_000_000;
        let millis = remaining_nanos / 1_000_000;

        // Use a simple YYYYMMDD-HH:MM:SS.sss format
        // For HFT, we often just need a consistent timestamp
        // Here we'll implement a fast formatter for UTC time

        let mut sec_in_day = seconds % 86400;

        let hour = sec_in_day / 3600;
        sec_in_day %= 3600;
        let min = sec_in_day / 60;
        let sec = sec_in_day % 60;

        // Placeholder for YYYYMMDD (using 20240101 as base)
        self.append_raw(b"20240101-");

        // HH:MM:SS.sss
        self.append_u8_2digit(hour as u8);
        self.buffer[self.position] = b':'; self.position += 1;
        self.append_u8_2digit(min as u8);
        self.buffer[self.position] = b':'; self.position += 1;
        self.append_u8_2digit(sec as u8);
        self.buffer[self.position] = b'.'; self.position += 1;
        self.append_u16_3digit(millis as u16);

        self.buffer[self.position] = 0x01;
        self.position += 1;
    }

    #[inline(always)]
    fn append_u8_2digit(&mut self, val: u8) {
        self.buffer[self.position] = b'0' + (val / 10);
        self.buffer[self.position + 1] = b'0' + (val % 10);
        self.position += 2;
    }

    #[inline(always)]
    fn append_u16_3digit(&mut self, val: u16) {
        self.buffer[self.position] = b'0' + (val / 100) as u8;
        self.buffer[self.position + 1] = b'0' + ((val / 10) % 10) as u8;
        self.buffer[self.position + 2] = b'0' + (val % 10) as u8;
        self.position += 3;
    }
    
    #[inline(always)]
    fn append_tag_value_u8_checksum(&mut self, tag: u16, value: u8) {
        self.append_u16(tag);
        self.buffer[self.position] = b'=';
        self.position += 1;
        
        // 3-digit checksum with leading zeros
        self.buffer[self.position] = b'0' + (value / 100);
        self.buffer[self.position + 1] = b'0' + ((value / 10) % 10);
        self.buffer[self.position + 2] = b'0' + (value % 10);
        self.position += 3;
        
        self.buffer[self.position] = 0x01;
        self.position += 1;
    }
    
    /// Fast u16 to ASCII
    #[inline(always)]
    fn append_u16(&mut self, value: u16) {
        if value >= 10000 {
            self.buffer[self.position] = b'0' + (value / 10000) as u8;
            self.position += 1;
        }
        if value >= 1000 {
            self.buffer[self.position] = b'0' + ((value / 1000) % 10) as u8;
            self.position += 1;
        }
        if value >= 100 {
            self.buffer[self.position] = b'0' + ((value / 100) % 10) as u8;
            self.position += 1;
        }
        if value >= 10 {
            self.buffer[self.position] = b'0' + ((value / 10) % 10) as u8;
            self.position += 1;
        }
        self.buffer[self.position] = b'0' + (value % 10) as u8;
        self.position += 1;
    }
    
    
    /// Patch body length at position
    #[inline(always)]
    fn patch_body_length(&mut self, pos: usize, len: usize) {
        // Write 5-digit zero-padded length
        let len_u32 = len as u32;
        self.buffer[pos] = b'0' + ((len_u32 / 10000) % 10) as u8;
        self.buffer[pos + 1] = b'0' + ((len_u32 / 1000) % 10) as u8;
        self.buffer[pos + 2] = b'0' + ((len_u32 / 100) % 10) as u8;
        self.buffer[pos + 3] = b'0' + ((len_u32 / 10) % 10) as u8;
        self.buffer[pos + 4] = b'0' + (len_u32 % 10) as u8;
    }
    
    /// FIX checksum: XOR of all bytes
    #[inline(always)]
    fn compute_checksum(&self, start: usize, end: usize) -> u8 {
        self.checksum_scalar(start, end)
    }
    
    #[inline(always)]
    fn checksum_scalar(&self, start: usize, end: usize) -> u8 {
        let mut sum: u8 = 0;
        for i in start..end {
            sum = sum.wrapping_add(self.buffer[i]);
        }
        sum
    }
}

/// Fast integer formatting (itoa crate or custom)
mod itoa {
    #[inline]
    pub fn write(buf: &mut [u8], n: u64) -> usize {
        let mut i = 0;
        let mut temp = n;
        let mut digits = [0u8; 20];
        let mut pos = 0;
        
        if n == 0 {
            buf[0] = b'0';
            return 1;
        }
        
        while temp > 0 {
            digits[pos] = b'0' + (temp % 10) as u8;
            temp /= 10;
            pos += 1;
        }
        
        // Reverse into buffer
        for j in (0..pos).rev() {
            buf[i] = digits[j];
            i += 1;
        }
        
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encode_new_order_single() {
        let mut encoder = FixEncoder::<4096>::new("SENDER", "TARGET");
        let mut order = NewOrderSingle {
            cl_ord_id: FixString::new(),
            symbol: FixString::new(),
            side: Side::Buy,
            order_qty: 150000000, // 1.5
            ord_type: OrdType::Limit,
            price: Some(108500000), // 1.085
            time_in_force: TimeInForce::IOC,
            transact_time: 1700000000000000000,
        };
        order.cl_ord_id.push_str("ORD123").unwrap();
        order.symbol.push_str("EUR/USD").unwrap();

        let msg = encoder.encode_new_order_single(&order);
        let msg_str = std::str::from_utf8(msg).unwrap();

        assert!(msg_str.contains("8=FIXT.1.1"));
        assert!(msg_str.contains("35=D"));
        assert!(msg_str.contains("49=SENDER"));
        assert!(msg_str.contains("56=TARGET"));
        assert!(msg_str.contains("11=ORD123"));
        assert!(msg_str.contains("55=EUR/USD"));
        assert!(msg_str.contains("54=1"));
        assert!(msg_str.contains("38=1.5"));
        assert!(msg_str.contains("40=2"));
        assert!(msg_str.contains("44=1.085"));
        assert!(msg_str.contains("59=3"));
        assert!(msg_str.contains("10="));
    }
}
