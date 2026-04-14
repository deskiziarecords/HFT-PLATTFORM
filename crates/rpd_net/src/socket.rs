//! TCP/UDP sockets with io_uring fast paths

use io_uring::opcode;
use io_uring::types::Fd;
use std::net::SocketAddr;
use std::os::unix::io::{AsRawFd, RawFd};

/// Fast TCP socket with registered buffers
pub struct FastTcp {
    fd: RawFd,
    registered_buf: Option<u16>, // Buffer group ID
}

impl FastTcp {
    pub fn new(fd: RawFd) -> Self {
        Self { fd, registered_buf: None }
    }
    
    pub fn set_registered_buffer(&mut self, bid: u16) {
        self.registered_buf = Some(bid);
    }
    
    /// Build io_uring SQE for send with registered buffer
    #[inline]
    pub fn send_sqe(&self, buf_ptr: *const u8, len: u32, flags: u8) -> opcode::Send {
        let sqe = opcode::Send::new(Fd(self.fd), buf_ptr, len);
        
        sqe.flags(flags as i32) // IOSQE_CQE_SKIP_SUCCESS for fire-and-forget
    }
    
    /// Build io_uring SQE for recv with registered buffer
    #[inline]
    pub fn recv_sqe(&self, _buf_index: u16, len: u32) -> opcode::Recv {
        let sqe = opcode::Recv::new(Fd(self.fd), std::ptr::null_mut(), len);
        
        sqe
    }
    
    /// Connect with fast timeout
    #[inline]
    pub fn connect_sqe(&self, addr: &socket2::SockAddr) -> opcode::Connect {
        opcode::Connect::new(Fd(self.fd), addr.as_ptr(), addr.len())
    }
    
    /// Enable kernel TLS (kTLS) for FIX encryption offload
    pub fn enable_ktls(&self) -> std::io::Result<()> {
        // TLS 1.3 offload to kernel (Linux 5.10+)
        // Reduces userspace crypto latency
        unimplemented!("kTLS setup")
    }
}

