use std::net::Ipv4Addr;

use crate::Message;

use sro_macro::ByteSize;
use sro_macro::Deserialize;
use sro_macro::SerializationError;
use sro_macro::Serialize;
use sro_macro_derive::*;

/// `0x6100 CLIENT_GATEWAY_PATCH_REQUEST` — the version check the **original**
/// launcher sends first on the gateway connection, before the shard list.
///
/// The body of the original v1.208 client is
/// `16 | 0900 "SR_Client" | d0 00 00 00` = locale `0x16` (22, vSRO), a
/// u16-length-prefixed module name, then the build version as a `u32`
/// (0xD0 = 208). It is encrypted on the wire — `0x6100` is in the
/// outbound-encryption allowlist (`client/src/net/frame.rs`).
///
/// OpenRoad's own client does not send it (its launcher does an `SV.T`
/// preflight instead), so this exists to *read* what a real client asks and to
/// let a test peer answer it. No in-tree sender yet.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PatchRequest {
    /// Region/locale byte the gateway gates content on (`0x16` = 22 for vSRO).
    pub locale: u8,
    /// Module name the client compiles in — `"SR_Client"` on the v1.208
    /// client.
    pub module_name: String,
    /// Client build number; `208` on the v1.208 client.
    pub version: u32,
}

/// `0xA100 SERVER_GATEWAY_PATCH_RESPONSE` — the launcher's go/no-go verdict.
///
/// `result == 1` means "up to date". `result == 2` carries a `PatchErrorCode`,
/// and only code `2` ("update available") is followed by the download-server
/// triple and the file list.
///
/// **The success case is two bytes on the wire, and this type models one.**
/// All 680 captured `0xA100` frames (2026-09-29 original-client capture) are
/// `01 00`, not `01`; the decoder reads the result byte and the second byte is
/// `[U]`. Our own test peer answers with the single byte and the original
/// launcher proceeds on it, so one byte is *sufficient* — it is not what the
/// real gateway sends. Re-encoding a captured frame therefore loses a byte.
/// Resolving it needs a second measurement, not a guess.
///
/// The launcher branches on exactly `1` (proceed) and `2` (version incorrect)
/// and reads nothing more in the success case.
///
/// **Minimal on purpose**: the `error_code == 2` file list (a `has-more`
/// sequence of id/name/path/size/packed entries) is *not* modelled. We never
/// send it, and modelling it would be guesswork. A real `result == 2` with
/// `error_code == 2` therefore deserializes only as far as the triple.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PatchResponse {
    /// `1` = up to date, `2` = rejected (see [`PatchError`]).
    pub result: u8,
    #[sro_packet(when = "result == 0x02")]
    pub error: Option<PatchError>,
}

/// The `result == 2` body. `error_code` is a `PatchErrorCode`: `1` invalid
/// version, `2` update available (the only code with a payload), `3` gateway
/// not in service, `4` abnormal module, `5` patch disabled. Kept a raw `u8` so
/// a code we have no name for cannot fail deserialization — the same reasoning
/// as [`crate::login::LoginError`].
///
/// Deliberately short of the original: after the version, code `2` carries the
/// file list for the download chain — entries prefixed by a `1` byte, each
/// `{u32 id, ascii name, ascii path, u32 size, u8 import_to_pk2}`
/// (JellyBitz/SilkroadLauncher, MIT, `GatewayModule.Server_PatchResponse`) `[S]`.
/// No capture has it: all 2,831 `0xA100` frames in 215 dump roots are `0100`,
/// result 1, up to date. Modelling it would be guessing a length-driving field
/// from one outside reader, so it stays documented instead of parsed; see
/// `docs/protocol/opcodes.md`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct PatchError {
    pub error_code: u8,
    #[sro_packet(when = "error_code == 0x02")]
    pub download_server_ip: Option<String>,
    #[sro_packet(when = "error_code == 0x02")]
    pub download_server_port: Option<u16>,
    #[sro_packet(when = "error_code == 0x02")]
    pub latest_version: Option<u32>,
}

/// `0x6104 CLIENT_GATEWAY_NOTICE_REQUEST` — the launcher's news request, the
/// packet it sends a few milliseconds after the patch verdict. Body: one
/// content-id byte, `0x16` on the v1.208 client — the same locale byte the
/// patch request carries.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct NoticeRequest {
    pub content_id: u8,
}

/// `0xA104 SERVER_GATEWAY_NOTICE_RESPONSE` — the launcher's news list, and the
/// packet it blocks on: with the notice service dead the launcher keeps
/// keepaliving forever and never offers its Start button.
///
/// A `u8`-counted list of [`Notice`]s `[V original handler]`. The only answer
/// we ever *send* is the empty one, a single `0` byte, which is the honest
/// answer for a server that has no notices; OpenRoad's own client never sends
/// `0x6104`.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct NoticeResponse {
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub notices: Vec<Notice>,
}

/// One launcher notice: a subject, an article, and its date as a Windows
/// `SYSTEMTIME`, eight `u16` `[V original handler]`.
#[derive(Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct Notice {
    pub subject: String,
    pub article: String,
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct ShardListRequest;

/// 0xA106 — the gateway's answer to the farm ping: a `u8`-counted list of
/// farms, nothing else. The original parses it inline in the login-UI pump as
/// a plain loop (`0086bfc0:142` reads the count, `:146-147` each entry's id
/// and address, `:208` bounds the loop), so a count of `0` is an empty list and
/// the packet ends there — there is no success flag and no error code.
#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct ShardListPingResponse {
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub farms: Vec<Farm>,
}

#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug, PartialEq)]
pub struct Farm {
    pub id: u8,
    /// Four octets in wire order: the original's dotted-quad formatting at
    /// `0086bfc0:161-162` prints the first wire byte as the first octet.
    pub ip: Ipv4Addr,
}

#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct ShardListPingRequest;

#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct ShardListResponse {
    #[sro_packet(list_type = "has-more")]
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub farms: Vec<FarmDetails>,
    #[sro_packet(list_type = "has-more")]
    #[sro_packet(max = none, reason = "s2c: only the server builds it")]
    pub shards: Vec<Shard>,
}

#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct FarmDetails {
    pub id: u8,
    pub name: String,
}

#[derive(Message, Serialize, Deserialize, ByteSize, Clone, Debug)]
pub struct Shard {
    pub id: u16,
    pub name: String,
    pub online_count: u16,
    pub capacity: u16,
    pub is_operating: bool,
    pub farm_id: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{judge, Verdict};
    use bytes::Bytes;

    /// The maintainer's capture, all 9 lines of `packet_dump/0xa106.log`:
    /// `01` count, `14` farm id, `7f 00 00 01` = 127.0.0.1 — the first wire
    /// byte is the first octet (`0086bfc0:161-162`).
    const CAPTURED: &[u8] = &[0x01, 0x14, 0x7f, 0x00, 0x00, 0x01];

    #[test]
    fn captured_single_farm_roundtrips() {
        let decoded =
            ShardListPingResponse::try_from(Bytes::from_static(CAPTURED)).expect("decodes");
        assert_eq!(
            decoded,
            ShardListPingResponse {
                farms: vec![Farm {
                    id: 0x14,
                    ip: Ipv4Addr::new(127, 0, 0, 1),
                }],
            }
        );
        let encoded: Bytes = decoded.into();
        assert_eq!(encoded.as_ref(), CAPTURED);
    }

    #[test]
    fn a_two_farm_body_decodes_to_two_entries() {
        // Synthetic: the maintainer's server only ever has one farm, which is
        // exactly why the old bool-plus-optional model round-tripped.
        let body = Bytes::from_static(&[
            0x02, 0x14, 0x7f, 0x00, 0x00, 0x01, 0x15, 0xc0, 0xa8, 0x01, 0x0a,
        ]);
        let decoded = ShardListPingResponse::try_from(body).expect("decodes");
        assert_eq!(decoded.farms.len(), 2);
        assert_eq!(decoded.farms[1].id, 0x15);
        assert_eq!(decoded.farms[1].ip, Ipv4Addr::new(192, 168, 1, 10));
    }

    #[test]
    fn a_zero_count_is_an_empty_list_not_an_error_code() {
        let decoded =
            ShardListPingResponse::try_from(Bytes::from_static(&[0x00])).expect("decodes");
        assert!(decoded.farms.is_empty());
    }

    /// The original v1.208 launcher's first gateway packet: locale `0x16`,
    /// u16-prefixed `"SR_Client"`, build `208` (`0xD0`).
    const PATCH_REQUEST_WIRE: &[u8] = &[
        0x16, 0x09, 0x00, b'S', b'R', b'_', b'C', b'l', b'i', b'e', b'n', b't', 0xd0, 0x00, 0x00,
        0x00,
    ];

    #[test]
    fn patch_request_roundtrips() {
        let decoded =
            PatchRequest::try_from(Bytes::from_static(PATCH_REQUEST_WIRE)).expect("decodes");
        assert_eq!(decoded.locale, 0x16);
        assert_eq!(decoded.module_name, "SR_Client");
        assert_eq!(decoded.version, 208);
        let encoded: Bytes = decoded.into();
        assert_eq!(encoded.as_ref(), PATCH_REQUEST_WIRE);
    }

    /// `result == 1` ("up to date") is the whole packet: one byte, no error
    /// block. A response that read further here would stall the launcher.
    #[test]
    fn an_up_to_date_patch_response_is_a_single_byte() {
        let decoded = PatchResponse::try_from(Bytes::from_static(&[0x01])).expect("decodes");
        assert_eq!(
            decoded,
            PatchResponse {
                result: 1,
                error: None,
            }
        );
        let encoded: Bytes = decoded.into();
        assert_eq!(encoded.as_ref(), &[0x01]);
    }

    /// Only error code `2` ("update available") carries the download triple.
    #[test]
    fn an_update_available_response_carries_the_download_triple() {
        const BODY: &[u8] = &[
            0x02, 0x02, 0x09, 0x00, 0x31, 0x32, 0x37, 0x2e, 0x30, 0x2e, 0x30, 0x2e, 0x31, 0xa3,
            0x3d, 0xd1, 0x00, 0x00, 0x00,
        ];
        let decoded = PatchResponse::try_from(Bytes::from_static(BODY)).expect("decodes");
        let error = decoded.error.clone().expect("result 2 carries an error");
        assert_eq!(error.error_code, 2);
        assert_eq!(error.download_server_ip.as_deref(), Some("127.0.0.1"));
        assert_eq!(error.download_server_port, Some(15779));
        assert_eq!(error.latest_version, Some(209));
        let encoded: Bytes = decoded.into();
        assert_eq!(encoded.as_ref(), BODY);
    }

    /// Any other error code ends after the code itself — "gateway not in
    /// service" (3) has no triple behind it.
    #[test]
    fn a_non_update_error_code_ends_after_the_code() {
        let decoded = PatchResponse::try_from(Bytes::from_static(&[0x02, 0x03])).expect("decodes");
        let error = decoded.error.clone().expect("result 2 carries an error");
        assert_eq!(error.error_code, 3);
        assert_eq!(error.download_server_ip, None);
        let encoded: Bytes = decoded.into();
        assert_eq!(encoded.as_ref(), &[0x02, 0x03]);
    }

    /// The news pair: the request is the locale byte; the answer is a counted
    /// list, empty in the only answer we send and read whole when it is not.
    #[test]
    fn notice_request_and_response_roundtrip() {
        let request = NoticeRequest::try_from(Bytes::from_static(&[0x16])).expect("decodes");
        assert_eq!(request.content_id, 0x16);
        let encoded: Bytes = request.into();
        assert_eq!(encoded.as_ref(), &[0x16]);

        let mut one = vec![0x01, 0x02, 0x00, b'H', b'i', 0x00, 0x00];
        one.extend([0xEA, 0x07, 0x0B, 0x00, 0x05, 0x00, 0x0D, 0x00]); // 2026-11, Friday the 13th
        one.extend([0x0C, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]); // 12:00:00.000
        for body in [&[0x00][..], &one] {
            assert_eq!(judge(0xA104, body), Verdict::Exact, "{body:02x?}");
        }
    }
}
