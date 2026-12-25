//! The security handshake of both roles, on logical packets.
//!
//! One state machine per role and no I/O: a packet goes in, the next step comes
//! out. The caller frames and sends the bodies, keeps the time and brings the
//! randomness, so a test can run both roles against each other in memory.
//!
//! The server opens with 0x5000: an initial Blowfish key, the seeds of the
//! sequence and CRC bytes the client puts on every frame, and its
//! Diffie-Hellman values. The client answers 0x5000 with its public value and
//! a signature only a peer with the shared secret can make. The server checks
//! it, answers with the mirrored signature, and both switch to the session
//! key; the client's 0x9000 completes it. Framing (the sequence and CRC checks,
//! decryption) is the transport's business: this module only decides what the
//! bodies say.

use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::blowfish::Blowfish;
use crate::key_exchange::{calc_challenge, calc_key, g_pow_x_mod_p, key_transform_value};

/// The opcode of every handshake packet but the last.
pub const SETUP: u16 = 0x5000;
/// The client's empty packet that completes the handshake.
pub const COMPLETE: u16 = 0x9000;

// The flag byte of the server's 0x5000: one bit per block that follows it, in
// this order.
const BLOWFISH: u8 = 0x02;
const SEEDS: u8 = 0x04;
const KEY_EXCHANGE: u8 = 0x08;
const CHALLENGE: u8 = 0x10;

/// Private values are 31-bit, as the client's [S original client].
const PRIVATE_BITS: u32 = 0x7FFF_FFFF;

/// Why the handshake ended without a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not the packet this step waits for.
    Opcode(u16),
    /// The body does not have the length its step or its flag byte asks for.
    Length(usize),
    /// A challenge without a key exchange before it, which proves nothing.
    KeyExchange,
    /// The peer did not prove that it derived the shared secret.
    Signature,
}

/// What both roles derive from the key exchange. The signatures mirror each
/// other, each role naming its own public value first: a peer that only echoes
/// what it received does not pass.
struct Exchange {
    secret: u32,
    server: u32,
    client: u32,
    cipher: Blowfish,
}

impl Exchange {
    fn new(secret: u32, server: u32, client: u32) -> Self {
        let cipher = Blowfish::new(&calc_key(secret, server, client))
            .expect("the handshake key has eight bytes");
        Self {
            secret,
            server,
            client,
            cipher,
        }
    }

    fn client_signature(&self) -> u64 {
        self.sign(self.client, self.server)
    }

    fn server_signature(&self) -> u64 {
        self.sign(self.server, self.client)
    }

    fn sign(&self, first: u32, second: u32) -> u64 {
        let mut value = BytesMut::from(&calc_challenge(self.secret, first, second)[..]);
        self.cipher.encrypt(&mut value);
        u64::from_le_bytes(value[..8].try_into().expect("a challenge has eight bytes"))
    }

    fn session_cipher(&self, handshake_key: u64) -> Blowfish {
        let key = Bytes::copy_from_slice(&handshake_key.to_le_bytes());
        Blowfish::new(&key_transform_value(key, self.secret, 3))
            .expect("the session key has eight bytes")
    }
}

pub mod server {
    use rand_core::RngCore;

    use super::*;

    /// What a session needs once the handshake is done.
    #[derive(Clone)]
    pub struct SessionKeys {
        pub blowfish: Blowfish,
        pub sequence_seed: u32,
        pub crc_seed: u32,
    }

    /// Where a handshake stands.
    pub enum Handshake {
        /// The opening 0x5000 is out; the client's answer is next.
        Opened(Opening),
        /// The challenge is out; the client's 0x9000 is next.
        Challenged(Box<SessionKeys>),
    }

    /// The server's secrets of one opening.
    pub struct Opening {
        private: u32,
        public: u32,
        prime: u32,
        handshake_key: u64,
        sequence_seed: u32,
        crc_seed: u32,
    }

    /// What the server does after a client packet.
    pub enum Step {
        /// Send this 0x5000 body and wait for the next packet.
        Answer(Handshake, Bytes),
        /// The handshake is done.
        Done(Box<SessionKeys>),
    }

    impl Handshake {
        /// A new handshake and the opening 0x5000 body. Every value is drawn
        /// per session.
        pub fn open(rng: &mut impl RngCore) -> (Handshake, Bytes) {
            let (sequence_seed, crc_seed) = (rng.next_u32() as u8, rng.next_u32() as u8);
            Self::seeded(rng, sequence_seed, crc_seed)
        }

        /// [`Self::open`] with the sequence and CRC seeds given. Both are
        /// bytes: the original client keeps only the low byte of the CRC seed
        /// (`sro_net::crc`), and the stub sends both as bytes, noting that the
        /// original server does [U]. A seed of 0 is legal; the client and
        /// `sro_net` map it the same way.
        pub fn seeded(
            rng: &mut impl RngCore,
            sequence_seed: u8,
            crc_seed: u8,
        ) -> (Handshake, Bytes) {
            let mut draw31 = || rng.next_u32() & PRIVATE_BITS;
            let (generator, prime, private) = (draw31(), draw31(), draw31());
            let opening = Opening {
                private,
                public: g_pow_x_mod_p(generator, private, prime),
                prime,
                handshake_key: rng.next_u64(),
                sequence_seed: u32::from(sequence_seed),
                crc_seed: u32::from(crc_seed),
            };
            let mut body = BytesMut::with_capacity(37);
            body.put_u8(BLOWFISH | SEEDS | KEY_EXCHANGE);
            body.put_u64_le(rng.next_u64());
            body.put_u32_le(opening.sequence_seed);
            body.put_u32_le(opening.crc_seed);
            body.put_u64_le(opening.handshake_key);
            body.put_u32_le(generator);
            body.put_u32_le(prime);
            body.put_u32_le(opening.public);
            (Handshake::Opened(opening), body.freeze())
        }

        /// The seeds of the client's sequence and CRC bytes, which it uses from
        /// its first answer on.
        pub fn seeds(&self) -> (u32, u32) {
            match self {
                Handshake::Opened(o) => (o.sequence_seed, o.crc_seed),
                Handshake::Challenged(keys) => (keys.sequence_seed, keys.crc_seed),
            }
        }

        /// One client packet.
        pub fn receive(self, opcode: u16, body: &[u8]) -> Result<Step, Refused> {
            match (self, opcode) {
                (Handshake::Opened(opening), SETUP) => opening.answer(body),
                (Handshake::Challenged(keys), COMPLETE) if body.is_empty() => Ok(Step::Done(keys)),
                (_, opcode) => Err(Refused::Opcode(opcode)),
            }
        }
    }

    impl Opening {
        /// The client's public value and signature; the mirrored signature back.
        fn answer(self, mut body: &[u8]) -> Result<Step, Refused> {
            if body.len() != 12 {
                return Err(Refused::Length(body.len()));
            }
            let (client, signature) = (body.get_u32_le(), body.get_u64_le());
            let secret = g_pow_x_mod_p(client, self.private, self.prime);
            let exchange = Exchange::new(secret, self.public, client);
            if exchange.client_signature() != signature {
                return Err(Refused::Signature);
            }
            let keys = SessionKeys {
                blowfish: exchange.session_cipher(self.handshake_key),
                sequence_seed: self.sequence_seed,
                crc_seed: self.crc_seed,
            };
            let mut challenge = BytesMut::with_capacity(9);
            challenge.put_u8(CHALLENGE);
            challenge.put_u64_le(exchange.server_signature());
            Ok(Step::Answer(
                Handshake::Challenged(Box::new(keys)),
                challenge.freeze(),
            ))
        }
    }
}

pub mod client {
    use super::*;

    /// What the server's packets gave the client. Each block of the opening is
    /// optional: whether a live gateway always sends all three is unknown [U],
    /// and refusing a login over an unproven rule would be the worse defect.
    #[derive(Default)]
    pub struct Keys {
        pub blowfish: Option<Blowfish>,
        /// The seeds of the sequence and CRC bytes. Without them both stay
        /// unseeded, which is not the same as a seed of 0.
        pub seeds: Option<(u32, u32)>,
    }

    /// Where a handshake stands.
    pub struct Handshake(State);

    enum State {
        /// The server's opening is next.
        Waiting { private: u32 },
        /// The opening is read; the server's challenge is next.
        Opened(Box<Opened>),
    }

    struct Opened {
        keys: Keys,
        /// With the key the session key is made from.
        exchange: Option<(Exchange, u64)>,
    }

    /// What the client does after a server packet.
    pub enum Step {
        /// Send this 0x5000 body and wait for the next packet. The frame
        /// already carries the sequence and CRC bytes of [`Handshake::seeds`].
        Answer(Handshake, Bytes),
        /// Send nothing: the opening came without a key exchange.
        Wait(Handshake),
        /// Send an empty 0x9000; the handshake is done.
        Done(Box<Keys>),
    }

    impl Handshake {
        /// `private` is the client's private value: draw a new one per session.
        pub fn new(private: u32) -> Handshake {
            Handshake(State::Waiting {
                private: private & PRIVATE_BITS,
            })
        }

        /// The seeds the opening carried, for the client's first answer on.
        pub fn seeds(&self) -> Option<(u32, u32)> {
            match &self.0 {
                State::Waiting { .. } => None,
                State::Opened(opened) => opened.keys.seeds,
            }
        }

        /// One server packet.
        pub fn receive(self, opcode: u16, body: &[u8]) -> Result<Step, Refused> {
            if opcode != SETUP {
                return Err(Refused::Opcode(opcode));
            }
            let flags = flags_of(body)?;
            match self.0 {
                State::Waiting { private } => open(private, flags, &body[1..]),
                State::Opened(opened) => opened.finish(flags, &body[1..]),
            }
        }
    }

    /// The flag byte of a body that is as long as its flags say. The reads
    /// behind it panic on a short buffer, and the body comes from a peer nobody
    /// has authenticated yet.
    fn flags_of(body: &[u8]) -> Result<u8, Refused> {
        let flags = *body.first().ok_or(Refused::Length(0))?;
        let blocks = [
            (BLOWFISH, 8),
            (SEEDS, 8),
            (KEY_EXCHANGE, 20),
            (CHALLENGE, 8),
        ];
        let expected: usize = blocks
            .iter()
            .filter(|(flag, _)| flags & flag != 0)
            .map(|(_, len)| len)
            .sum();
        if body.len() != 1 + expected {
            return Err(Refused::Length(body.len()));
        }
        Ok(flags)
    }

    fn open(private: u32, flags: u8, mut blocks: &[u8]) -> Result<Step, Refused> {
        if flags & CHALLENGE != 0 {
            return Err(Refused::KeyExchange);
        }
        let mut keys = Keys::default();
        if flags & BLOWFISH != 0 {
            let key = blocks.get_u64_le().to_le_bytes();
            keys.blowfish = Some(Blowfish::new(&key).expect("the initial key has eight bytes"));
        }
        if flags & SEEDS != 0 {
            keys.seeds = Some((blocks.get_u32_le(), blocks.get_u32_le()));
        }
        if flags & KEY_EXCHANGE == 0 {
            let opened = Opened {
                keys,
                exchange: None,
            };
            return Ok(Step::Wait(Handshake(State::Opened(Box::new(opened)))));
        }

        let handshake_key = blocks.get_u64_le();
        let (generator, prime) = (blocks.get_u32_le(), blocks.get_u32_le());
        let server = blocks.get_u32_le();
        let client = g_pow_x_mod_p(generator, private, prime);
        let secret = g_pow_x_mod_p(server, private, prime);
        let exchange = Exchange::new(secret, server, client);
        let mut answer = BytesMut::with_capacity(12);
        answer.put_u32_le(client);
        answer.put_u64_le(exchange.client_signature());
        keys.blowfish = Some(exchange.cipher);
        let opened = Opened {
            keys,
            exchange: Some((exchange, handshake_key)),
        };
        Ok(Step::Answer(
            Handshake(State::Opened(Box::new(opened))),
            answer.freeze(),
        ))
    }

    impl Opened {
        /// The server's signature; with it, the session key.
        ///
        /// Deliberate deviation (ADR 0009): after a key exchange the signature
        /// is required, whatever the original client does without it. A peer
        /// that never proved the shared secret is not one to trust, and a
        /// correct server always sends the proof.
        fn finish(mut self, flags: u8, mut blocks: &[u8]) -> Result<Step, Refused> {
            match (&self.exchange, flags & CHALLENGE != 0) {
                (Some((exchange, handshake_key)), true) => {
                    if blocks.get_u64_le() != exchange.server_signature() {
                        return Err(Refused::Signature);
                    }
                    self.keys.blowfish = Some(exchange.session_cipher(*handshake_key));
                }
                (Some(_), false) => return Err(Refused::Signature),
                (None, true) => return Err(Refused::KeyExchange),
                (None, false) => {}
            }
            Ok(Step::Done(Box::new(self.keys)))
        }
    }
}

#[cfg(test)]
mod tests {
    use rand_core::RngCore;

    use super::*;

    /// Repeatable randomness (splitmix64).
    struct Draws(u64);

    impl RngCore for Draws {
        fn next_u32(&mut self) -> u32 {
            self.next_u64() as u32
        }

        fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn fill_bytes(&mut self, dest: &mut [u8]) {
            rand_core::impls::fill_bytes_via_next(self, dest)
        }

        fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
            self.fill_bytes(dest);
            Ok(())
        }
    }

    const PRIVATE: u32 = 0x0BAD_C0DE;

    /// Two ciphers with the same key turn the same block into the same bytes.
    fn sample(cipher: &Blowfish) -> [u8; 8] {
        let mut block = [7; 8];
        cipher.encrypt(&mut block);
        block
    }

    /// A recorded server's opening, all three blocks.
    fn recorded_opening() -> Vec<u8> {
        let mut body = BytesMut::new();
        body.put_u8(BLOWFISH | SEEDS | KEY_EXCHANGE);
        body.put_u64_le(0x2C47_84D7_180C_3B2D);
        body.put_u32_le(0xDE20_6F6C);
        body.put_u32_le(0xB9);
        body.put_u64_le(0x4180_CC82_3187_35B4);
        body.put_u32_le(8662);
        body.put_u32_le(2_622_084_571);
        body.put_u32_le(2_043_001_406);
        body.to_vec()
    }

    /// The client behind [`recorded_opening`], waiting for the challenge, and
    /// its answer.
    fn answered() -> (client::Handshake, Bytes) {
        let client = client::Handshake::new(PRIVATE);
        let Ok(client::Step::Answer(client, answer)) = client.receive(SETUP, &recorded_opening())
        else {
            panic!("the opening is accepted");
        };
        (client, answer)
    }

    /// The signature formula written out: it must not go through
    /// [`Exchange`], or an error there would agree with itself.
    fn signature(secret: u32, server: u32, client: u32, first: u32, second: u32) -> u64 {
        let cipher = Blowfish::new(&calc_key(secret, server, client)).unwrap();
        let mut value = BytesMut::from(&calc_challenge(secret, first, second)[..]);
        cipher.encrypt(&mut value);
        u64::from_le_bytes(value[..8].try_into().unwrap())
    }

    #[test]
    fn both_roles_end_with_the_same_session() {
        for seed in 0..64 {
            let (server, opening) = server::Handshake::open(&mut Draws(seed));
            // The flag byte 0x0E and 8 + 8 + 20 bytes behind it.
            assert_eq!((opening[0], opening.len()), (0x0E, 37));
            let client = client::Handshake::new(Draws(!seed).next_u32());

            let Ok(client::Step::Answer(client, answer)) = client.receive(SETUP, &opening) else {
                panic!("seed {seed}: the opening is accepted");
            };
            assert_eq!(client.seeds(), Some(server.seeds()));
            let Ok(server::Step::Answer(server, challenge)) = server.receive(SETUP, &answer) else {
                panic!("seed {seed}: the answer is accepted");
            };
            let Ok(client::Step::Done(theirs)) = client.receive(SETUP, &challenge) else {
                panic!("seed {seed}: the challenge is accepted");
            };
            let Ok(server::Step::Done(ours)) = server.receive(COMPLETE, &[]) else {
                panic!("seed {seed}: 0x9000 completes it");
            };
            assert_eq!(theirs.seeds, Some((ours.sequence_seed, ours.crc_seed)));
            let their_cipher = theirs.blowfish.as_ref().expect("a session key");
            assert_eq!(sample(their_cipher), sample(&ours.blowfish), "seed {seed}");
        }
    }

    /// The client's half against the formulas, on a recorded opening.
    #[test]
    fn the_client_answers_a_recorded_opening() {
        let (generator, prime, server) = (8662, 2_622_084_571, 2_043_001_406);
        let public = g_pow_x_mod_p(generator, PRIVATE, prime);
        let secret = g_pow_x_mod_p(server, PRIVATE, prime);

        let (client, answer) = answered();
        assert_eq!(client.seeds(), Some((0xDE20_6F6C, 0xB9)));
        let ours = signature(secret, server, public, public, server);
        assert_eq!(
            answer[..],
            [&public.to_le_bytes()[..], &ours.to_le_bytes()].concat()
        );

        let theirs = signature(secret, server, public, server, public);
        assert_ne!(ours, theirs, "an echoed signature must not pass");
        let challenge = [&[CHALLENGE][..], &theirs.to_le_bytes()].concat();
        let Ok(client::Step::Done(keys)) = client.receive(SETUP, &challenge) else {
            panic!("the challenge is accepted");
        };
        let handshake_key = Bytes::copy_from_slice(&0x4180_CC82_3187_35B4_u64.to_le_bytes());
        let session = Blowfish::new(&key_transform_value(handshake_key, secret, 3)).unwrap();
        assert_eq!(sample(keys.blowfish.as_ref().unwrap()), sample(&session));
    }

    /// Flipping any bit of the server's signature is enough, and so is sending
    /// the client's own signature back.
    #[test]
    fn a_server_without_the_shared_secret_is_refused() {
        let (generator, prime, server) = (8662, 2_622_084_571, 2_043_001_406);
        let public = g_pow_x_mod_p(generator, PRIVATE, prime);
        let secret = g_pow_x_mod_p(server, PRIVATE, prime);
        let genuine = signature(secret, server, public, server, public);
        let echo = signature(secret, server, public, public, server);
        for forged in (0..64).map(|bit| genuine ^ (1 << bit)).chain([echo]) {
            let (client, _) = answered();
            let challenge = [&[CHALLENGE][..], &forged.to_le_bytes()].concat();
            let refused = client.receive(SETUP, &challenge).err();
            assert_eq!(refused, Some(Refused::Signature), "{forged:#x}");
        }
    }

    /// Leaving the signature out proves as little as forging it.
    #[test]
    fn a_server_that_skips_its_signature_is_refused() {
        let (client, _) = answered();
        assert_eq!(client.receive(SETUP, &[0]).err(), Some(Refused::Signature));
    }

    #[test]
    fn a_client_without_the_shared_secret_is_refused() {
        let (server, opening) = server::Handshake::open(&mut Draws(1));
        let client = client::Handshake::new(PRIVATE);
        let Ok(client::Step::Answer(_, answer)) = client.receive(SETUP, &opening) else {
            panic!("the opening is accepted");
        };
        let mut answer = answer.to_vec();
        answer[11] ^= 1;
        assert_eq!(
            server.receive(SETUP, &answer).err(),
            Some(Refused::Signature)
        );
    }

    #[test]
    fn a_body_of_another_length_is_refused() {
        for len in [0, 11, 13] {
            let (server, _) = server::Handshake::open(&mut Draws(1));
            let refused = server.receive(SETUP, &vec![0; len]).err();
            assert_eq!(refused, Some(Refused::Length(len)));
        }
        let long = [recorded_opening(), vec![0]].concat();
        for len in [0, 1, 36, 38] {
            let refused = client::Handshake::new(PRIVATE).receive(SETUP, &long[..len]);
            assert_eq!(refused.err(), Some(Refused::Length(len)));
        }
        for len in [1, 8] {
            let (client, _) = answered();
            let refused = client.receive(SETUP, &[CHALLENGE; 8][..len]).err();
            assert_eq!(refused, Some(Refused::Length(len)));
        }
    }

    #[test]
    fn the_steps_come_in_their_order() {
        let (server, _) = server::Handshake::open(&mut Draws(1));
        assert_eq!(
            server.receive(COMPLETE, &[]).err(),
            Some(Refused::Opcode(COMPLETE))
        );
        let client = client::Handshake::new(PRIVATE);
        assert_eq!(
            client.receive(0x2001, &[]).err(),
            Some(Refused::Opcode(0x2001))
        );
    }

    /// The client takes an opening with fewer blocks. It then has nothing to
    /// answer, and a challenge would prove nothing.
    #[test]
    fn an_opening_without_a_key_exchange_gets_no_answer() {
        let mut opening = vec![SEEDS];
        opening.extend([3, 0, 0, 0, 5, 0, 0, 0]);
        let waiting = || {
            let client = client::Handshake::new(PRIVATE);
            let Ok(client::Step::Wait(client)) = client.receive(SETUP, &opening) else {
                panic!("nothing to send");
            };
            client
        };
        let Ok(client::Step::Done(keys)) = waiting().receive(SETUP, &[0]) else {
            panic!("the second packet completes it");
        };
        assert_eq!(keys.seeds, Some((3, 5)));
        assert!(keys.blowfish.is_none());

        let mut challenge = vec![CHALLENGE];
        challenge.extend([0; 8]);
        let refused = waiting().receive(SETUP, &challenge).err();
        assert_eq!(refused, Some(Refused::KeyExchange));
        let first = client::Handshake::new(PRIVATE).receive(SETUP, &challenge);
        assert_eq!(first.err(), Some(Refused::KeyExchange));
    }
}
