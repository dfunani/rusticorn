//! Minimal WebSocket framing with RSV1 support for permessage-deflate.

use bytes::{Buf, BufMut, BytesMut};
use fastwebsockets::{OpCode, WebSocketError};
use tokio::io::{AsyncRead, AsyncReadExt};

pub struct RawFrame {
    pub fin: bool,
    pub rsv1: bool,
    pub opcode: OpCode,
    pub payload: Vec<u8>,
}

pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<RawFrame, WebSocketError> {
    let mut header = [0u8; 2];
    reader
        .read_exact(&mut header)
        .await
        .map_err(|_| WebSocketError::ConnectionClosed)?;

    let fin = header[0] & 0x80 != 0;
    let rsv1 = header[0] & 0x40 != 0;
    let rsv2 = header[0] & 0x20 != 0;
    let rsv3 = header[0] & 0x10 != 0;
    if rsv2 || rsv3 {
        return Err(WebSocketError::ReservedBitsNotZero);
    }

    let opcode = OpCode::try_from(header[0] & 0x0f)?;
    let masked = header[1] & 0x80 != 0;
    let mut len = (header[1] & 0x7f) as usize;

    if len == 126 {
        let mut ext = [0u8; 2];
        reader
            .read_exact(&mut ext)
            .await
            .map_err(|_| WebSocketError::ConnectionClosed)?;
        len = u16::from_be_bytes(ext) as usize;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        reader
            .read_exact(&mut ext)
            .await
            .map_err(|_| WebSocketError::ConnectionClosed)?;
        len = u64::from_be_bytes(ext) as usize;
    }

    let mask = if masked {
        let mut m = [0u8; 4];
        reader
            .read_exact(&mut m)
            .await
            .map_err(|_| WebSocketError::ConnectionClosed)?;
        Some(m)
    } else {
        None
    };

    let mut payload = vec![0u8; len];
    if len > 0 {
        reader
            .read_exact(&mut payload)
            .await
            .map_err(|_| WebSocketError::ConnectionClosed)?;
    }

    if let Some(mask) = mask {
        for (i, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[i % 4];
        }
    }

    Ok(RawFrame {
        fin,
        rsv1,
        opcode,
        payload,
    })
}

pub fn write_frame(buf: &mut BytesMut, fin: bool, rsv1: bool, opcode: OpCode, payload: &[u8]) {
    let mut b0 = opcode as u8;
    if fin {
        b0 |= 0x80;
    }
    if rsv1 {
        b0 |= 0x40;
    }
    buf.put_u8(b0);

    let len = payload.len();
    if len < 126 {
        buf.put_u8(len as u8);
    } else if len <= 0xffff {
        buf.put_u8(126);
        buf.put_u16(len as u16);
    } else {
        buf.put_u8(127);
        buf.put_u64(len as u64);
    }
    buf.extend_from_slice(payload);
}
