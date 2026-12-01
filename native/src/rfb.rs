//! The RFB (VNC) stream between Bridge's viewer and the agent's desktop.
//!
//! noVNC's view-only mode is only a UI hint, so the runtime parses everything a viewer sends and
//! forwards input (keys, pointer, clipboard) only while that viewer holds the control lease. The
//! messages that pass are also returned, which is how a takeover can be recorded as steps.
//! Layouts follow RFC 6143 §7.5 plus the TigerVNC extensions noVNC uses.

use anyhow::{Result, bail};

/// Input a viewer sent (only reported when it was forwarded).
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Pointer { mask: u8, x: u16, y: u16 },
    Key { down: bool, keysym: u32 },
    Clipboard { bytes: usize },
}

const MAX_CUT_TEXT: usize = 256 * 1024;

/// Parses the viewer→desktop byte stream, which doesn't align with WebSocket frames.
pub struct ClientFilter {
    buf: Vec<u8>,
    /// Version (12 bytes), security type (1), ClientInit (1). Xvnc runs `-SecurityTypes None`.
    handshake_left: usize,
}

impl Default for ClientFilter {
    fn default() -> Self {
        ClientFilter {
            buf: Vec::new(),
            handshake_left: 14,
        }
    }
}

impl ClientFilter {
    /// Returns the bytes allowed through and the input among them. `allow_input` is asked per
    /// message, so a lease change applies from the very next key or pointer event.
    pub fn feed(
        &mut self,
        chunk: &[u8],
        allow_input: &dyn Fn() -> bool,
    ) -> Result<(Vec<u8>, Vec<Input>)> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        let mut inputs = Vec::new();
        if self.handshake_left > 0 {
            let take = self.handshake_left.min(self.buf.len());
            let mut head: Vec<u8> = self.buf.drain(..take).collect();
            self.handshake_left -= take;
            // ClientInit's shared flag: always shared, so one viewer never disconnects another.
            if self.handshake_left == 0
                && let Some(last) = head.last_mut()
            {
                *last = 1;
            }
            out.extend_from_slice(&head);
            if self.handshake_left > 0 {
                return Ok((out, inputs));
            }
        }
        while !self.buf.is_empty() {
            let Some(len) = self.message_length()? else {
                break;
            };
            if self.buf.len() < len {
                break;
            }
            let msg: Vec<u8> = self.buf.drain(..len).collect();
            let input = match msg[0] {
                4 => Some(Input::Key {
                    down: msg[1] != 0,
                    keysym: u32::from_be_bytes([msg[4], msg[5], msg[6], msg[7]]),
                }),
                5 => Some(Input::Pointer {
                    mask: msg[1],
                    x: u16::from_be_bytes([msg[2], msg[3]]),
                    y: u16::from_be_bytes([msg[4], msg[5]]),
                }),
                6 => Some(Input::Clipboard { bytes: len - 8 }),
                255 => Some(Input::Key {
                    down: u16::from_be_bytes([msg[2], msg[3]]) != 0,
                    keysym: u32::from_be_bytes([msg[4], msg[5], msg[6], msg[7]]),
                }),
                // Resizing would move everything under the agent: never forwarded.
                251 => continue,
                _ => None,
            };
            if let Some(i) = input {
                if !allow_input() {
                    continue;
                }
                inputs.push(i);
            }
            out.extend_from_slice(&msg);
        }
        Ok((out, inputs))
    }

    fn message_length(&self) -> Result<Option<usize>> {
        let b = &self.buf;
        let need = |n: usize| b.len() >= n;
        Ok(match b[0] {
            0 => Some(20),   // SetPixelFormat
            3 => Some(10),   // FramebufferUpdateRequest
            4 => Some(8),    // KeyEvent
            5 => Some(6),    // PointerEvent
            150 => Some(10), // EnableContinuousUpdates
            255 => Some(12), // QEMU Extended KeyEvent
            2 => need(4).then(|| 4 + 4 * u16::from_be_bytes([b[2], b[3]]) as usize), // SetEncodings
            6 => {
                if !need(8) {
                    None
                } else {
                    // Extended clipboard uses a negative length.
                    let n = i32::from_be_bytes([b[4], b[5], b[6], b[7]]).unsigned_abs() as usize;
                    if n > MAX_CUT_TEXT {
                        bail!("clipboard message too large");
                    }
                    Some(8 + n)
                }
            }
            248 => need(9).then(|| 9 + b[8] as usize), // Fence
            251 => need(8).then(|| 8 + 16 * b[6] as usize), // SetDesktopSize
            t => bail!("unknown RFB client message {t}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handshake() -> Vec<u8> {
        let mut v = b"RFB 003.008\n".to_vec();
        v.push(1); // security: None
        v.push(0); // ClientInit: not shared (gets forced to shared)
        v
    }

    #[test]
    fn input_passes_only_for_the_lease_holder() {
        let mut f = ClientFilter::default();
        let (out, _) = f.feed(&handshake(), &|| false).unwrap();
        assert_eq!(out.last(), Some(&1), "shared flag forced");
        let mut stream = vec![3, 0, 0, 0, 0, 0, 1, 0, 1, 0]; // update request
        stream.extend_from_slice(&[5, 1, 0, 10, 0, 20]); // pointer
        stream.extend_from_slice(&[4, 1, 0, 0, 0, 0, 0, 0x61]); // key 'a'
        stream.extend_from_slice(&[2, 0, 0, 1, 0, 0, 0, 7]); // SetEncodings(1)
        // Split mid-message: the parser must hold partial input.
        let (a, i1) = f.feed(&stream[..13], &|| false).unwrap();
        let (b, i2) = f.feed(&stream[13..], &|| false).unwrap();
        assert!(i1.is_empty() && i2.is_empty());
        let passed: Vec<u8> = [a, b].concat();
        assert_eq!(
            passed.len(),
            10 + 8,
            "only the update request and SetEncodings"
        );

        let (out, inputs) = f.feed(&stream[10..24], &|| true).unwrap();
        assert_eq!(out.len(), 14);
        assert_eq!(
            inputs,
            vec![
                Input::Pointer {
                    mask: 1,
                    x: 10,
                    y: 20
                },
                Input::Key {
                    down: true,
                    keysym: 0x61
                }
            ]
        );
    }

    #[test]
    fn resize_and_unknown_messages_never_pass() {
        let mut f = ClientFilter::default();
        f.feed(&handshake(), &|| true).unwrap();
        let mut resize = vec![251, 0, 4, 0, 3, 0, 1, 0];
        resize.extend_from_slice(&[0; 16]);
        let (out, _) = f.feed(&resize, &|| true).unwrap();
        assert!(out.is_empty());
        assert!(f.feed(&[99, 0, 0], &|| true).is_err());
        let mut g = ClientFilter::default();
        g.feed(&handshake(), &|| true).unwrap();
        assert!(
            g.feed(&[6, 0, 0, 0, 0x7f, 0, 0, 0], &|| true).is_err(),
            "huge clipboard"
        );
    }
}
