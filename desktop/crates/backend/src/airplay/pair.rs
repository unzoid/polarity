//! How a TV and this app get to know each other, as HomeKit does it. The first time the TV shows a code, and both
//! prove that they know it without saying it (SRP). From then on each knows the other by its key.

use super::wire::{Answer, Line, Lock};
use getrandom::fill;
use num_bigint::BigUint;
use ring::agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral};
use ring::digest::{Context, SHA512};
use ring::rand::SystemRandom;
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair as _};
use serde::{Deserialize, Serialize};

const HEADERS: &[(&str, &str)] =
    &[("User-Agent", "AirPlay/320.20"), ("X-Apple-HKP", "3"), ("Content-Type", "application/octet-stream")];

/// The group of 3072 bits from RFC 5054, whose generator is 5.
const PRIME: &str = "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B\
302B0A6DF25F14374FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7EDEE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D\
C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB9ED529077096966D670C354E4ABC9804F1746C08CA18217C\
32905E462E36CE3BE39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF6955817183995497CEA956AE515D2261898FA051015728E5A8AAAC42D\
AD33170D04507A33A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6B\
F12FFA06D98A0864D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E208E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CA\
FFFFFFFFFFFFFFFF";
const WIDE: usize = 384;

mod tag {
    pub const METHOD: u8 = 0;
    pub const NAME: u8 = 1;
    pub const SALT: u8 = 2;
    pub const KEY: u8 = 3;
    pub const PROOF: u8 = 4;
    pub const SEALED: u8 = 5;
    pub const STEP: u8 = 6;
    pub const ERROR: u8 = 7;
    pub const SIGNATURE: u8 = 10;
    pub const ABOUT: u8 = 17;
}

/// Why nobody was let in.
#[derive(Debug)]
pub enum Refusal {
    /// The code was another one.
    Code,
    /// The TV does not know this app, or not any more.
    Stranger(String),
    /// It is gone.
    Lost(String),
}

impl From<std::io::Error> for Refusal {
    fn from(error: std::io::Error) -> Self {
        Self::Lost(error.to_string())
    }
}

fn stranger(why: impl Into<String>) -> Refusal {
    Refusal::Stranger(why.into())
}

/// What this app and a TV know each other by.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Bond {
    name: String,
    secret: Vec<u8>,
    tv: Vec<u8>,
    tv_key: Vec<u8>,
}

/// The TV shows its code.
pub struct Asked {
    salt: Vec<u8>,
    key: Vec<u8>,
}

/// Has the TV show a code.
pub async fn ask(line: &mut Line) -> Result<Asked, Refusal> {
    line.http("POST", "/pair-pin-start", HEADERS, &[]).await?;
    let answer = say(line, "/pair-setup", &[(tag::METHOD, &[0]), (tag::STEP, &[1])]).await?;
    Ok(Asked { salt: answer.need(tag::SALT)?, key: answer.need(tag::KEY)? })
}

/// Proves that somebody read the code.
pub async fn answer(line: &mut Line, asked: &Asked, code: &str) -> Result<Bond, Refusal> {
    // One that begins with nothing is written in two ways, so another one is taken.
    let proof = loop {
        let proof = Proof::new(&random()?, &asked.salt, &asked.key, code);
        let proof = proof.ok_or_else(|| stranger("a key of nothing"))?;
        if proof.public.len() == WIDE {
            break proof;
        }
    };
    let steps = [(tag::STEP, &[3][..]), (tag::KEY, &proof.public), (tag::PROOF, &proof.own)];
    let answer = match say(line, "/pair-setup", &steps).await {
        // Whatever it is that it has against this, it is about the code.
        Err(Refusal::Stranger(_)) => return Err(Refusal::Code),
        answer => answer?,
    };
    if answer.need(tag::PROOF)? != proof.theirs {
        return Err(stranger("the TV does not know its code"));
    }
    let (secret, name) = (random()?, uuid::Uuid::new_v4().to_string());
    let own = Ed25519KeyPair::from_seed_unchecked(&secret).map_err(|_| stranger("no key"))?;
    let public = own.public_key().as_ref();
    let signs = derive(&proof.shared, "Pair-Setup-Controller-Sign-Salt", "Pair-Setup-Controller-Sign-Info");
    let signature = own.sign(&[&signs, name.as_bytes(), public].concat());
    let mut told = pack(&[(tag::NAME, name.as_bytes()), (tag::KEY, public), (tag::SIGNATURE, signature.as_ref())]);
    // The name in the list of the TV, as `{"name": "Polarity"}` in the format of Apple.
    told.extend(pack(&[(tag::ABOUT, b"\xe1\x44name\x48Polarity")]));
    let lock = Lock::new(&derive(&proof.shared, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info"));
    let sealed = lock.seal(b"PS-Msg05", &told);
    let answer = say(line, "/pair-setup", &[(tag::STEP, &[5]), (tag::SEALED, &sealed)]).await?;
    // Nobody else could have sealed this, so its signature says nothing more.
    let opened = lock.open(b"PS-Msg06", &answer.need(tag::SEALED)?).ok_or_else(|| stranger("not sealed by the TV"))?;
    let about = Parts::read(&opened);
    Ok(Bond { name, secret: secret.to_vec(), tv: about.need(tag::NAME)?, tv_key: about.need(tag::KEY)? })
}

/// Both show who they are. What is said after that is sealed with keys made from the result.
pub async fn verify(line: &mut Line, bond: &Bond) -> Result<Vec<u8>, Refusal> {
    let own = Ed25519KeyPair::from_seed_unchecked(&bond.secret).map_err(|_| stranger("no key"))?;
    let secret = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new()).map_err(|_| stranger("no key"))?;
    let public = secret.compute_public_key().map_err(|_| stranger("no key"))?;
    let public = public.as_ref();
    let answer = say(line, "/pair-verify", &[(tag::STEP, &[1]), (tag::KEY, public)]).await?;
    let theirs = answer.need(tag::KEY)?;
    let shared = agree_ephemeral(secret, &UnparsedPublicKey::new(&X25519, &theirs), <[u8]>::to_vec)
        .map_err(|_| stranger("a key of nothing"))?;
    let lock = Lock::new(&derive(&shared, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info"));
    let opened = lock.open(b"PV-Msg02", &answer.need(tag::SEALED)?).ok_or_else(|| stranger("not sealed by the TV"))?;
    let about = Parts::read(&opened);
    let signed = [&theirs, &bond.tv, public].concat();
    let is_known = about.need(tag::NAME)? == bond.tv
        && ring::signature::UnparsedPublicKey::new(&ED25519, &bond.tv_key)
            .verify(&signed, &about.need(tag::SIGNATURE)?)
            .is_ok();
    if !is_known {
        return Err(stranger("another TV"));
    }
    let signature = own.sign(&[public, bond.name.as_bytes(), &theirs].concat());
    let told = pack(&[(tag::NAME, bond.name.as_bytes()), (tag::SIGNATURE, signature.as_ref())]);
    let sealed = lock.seal(b"PV-Msg03", &told);
    say(line, "/pair-verify", &[(tag::STEP, &[3]), (tag::SEALED, &sealed)]).await?;
    Ok(shared)
}

async fn say(line: &mut Line, path: &str, parts: &[(u8, &[u8])]) -> Result<Parts, Refusal> {
    let Answer { status, body } = line.http("POST", path, HEADERS, &pack(parts)).await?;
    let answer = Parts::read(&body);
    match answer.get(tag::ERROR) {
        Some(error) => Err(stranger(format!("the TV says no to {path}: {error:?}"))),
        None if status >= 300 => Err(stranger(format!("the TV says {status} to {path}"))),
        None => Ok(answer),
    }
}

fn random() -> Result<[u8; 32], Refusal> {
    let mut bytes = [0; 32];
    fill(&mut bytes).map_err(|error| Refusal::Lost(error.to_string()))?;
    Ok(bytes)
}

/// Makes a key for one purpose out of a shared secret.
pub fn derive(secret: &[u8], salt: &str, info: &str) -> [u8; 32] {
    let mut key = [0; 32];
    let salt = ring::hkdf::Salt::new(ring::hkdf::HKDF_SHA512, salt.as_bytes());
    let made =
        salt.extract(secret).expand(&[info.as_bytes()], ring::hkdf::HKDF_SHA256).and_then(|made| made.fill(&mut key));
    made.expect("32 bytes are fewer than there can be");
    key
}

/// Named values. A long one is in several pieces after each other.
struct Parts(Vec<(u8, Vec<u8>)>);

impl Parts {
    fn read(mut bytes: &[u8]) -> Self {
        let mut all: Vec<(u8, Vec<u8>)> = Vec::new();
        let mut goes_on = false;
        while let [tag, length, rest @ ..] = bytes {
            let (value, rest) = rest.split_at(usize::from(*length).min(rest.len()));
            match all.last_mut() {
                Some((last, whole)) if goes_on && last == tag => whole.extend(value),
                _ => all.push((*tag, value.to_vec())),
            }
            goes_on = *length == u8::MAX;
            bytes = rest;
        }
        Self(all)
    }

    fn get(&self, tag: u8) -> Option<&[u8]> {
        self.0.iter().find(|(own, _)| *own == tag).map(|(_, value)| &value[..])
    }

    fn need(&self, tag: u8) -> Result<Vec<u8>, Refusal> {
        self.get(tag).map(<[u8]>::to_vec).ok_or_else(|| stranger(format!("part {tag} is missing")))
    }
}

fn pack(parts: &[(u8, &[u8])]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (tag, value) in parts {
        for piece in value.chunks(usize::from(u8::MAX)) {
            bytes.extend([*tag, piece.len() as u8]);
            bytes.extend(piece);
        }
    }
    bytes
}

/// What shows that both know the code.
struct Proof {
    public: Vec<u8>,
    own: Vec<u8>,
    theirs: Vec<u8>,
    shared: Vec<u8>,
}

fn hash(parts: &[&[u8]]) -> Vec<u8> {
    let mut context = Context::new(&SHA512);
    parts.iter().for_each(|part| context.update(part));
    context.finish().as_ref().to_vec()
}

fn wide(number: &BigUint) -> Vec<u8> {
    let bytes = number.to_bytes_be();
    [vec![0; WIDE - bytes.len()], bytes].concat()
}

impl Proof {
    fn new(secret: &[u8], salt: &[u8], theirs: &[u8], code: &str) -> Option<Self> {
        let prime = BigUint::parse_bytes(PRIME.as_bytes(), 16)?;
        let (five, secret) = (BigUint::from(5u8), BigUint::from_bytes_be(secret));
        let public = five.modpow(&secret, &prime);
        let their_number = BigUint::from_bytes_be(theirs) % &prime;
        if their_number == BigUint::ZERO {
            return None;
        }
        let number = |parts: &[&[u8]]| BigUint::from_bytes_be(&hash(parts));
        let scramble = number(&[&wide(&public), &wide(&their_number)]);
        let multiplier = number(&[&prime.to_bytes_be(), &wide(&five)]);
        let code = number(&[salt, &hash(&[b"Pair-Setup:", code.as_bytes()])]);
        // `their - multiplier * 5^code`, kept above zero.
        let known = multiplier * five.modpow(&code, &prime) % &prime;
        let base = (their_number + &prime - known) % &prime;
        let shared = hash(&[&base.modpow(&(secret + scramble * code), &prime).to_bytes_be()]);
        let public = public.to_bytes_be();
        let (of_prime, of_five) = (hash(&[&prime.to_bytes_be()]), hash(&[&[5]]));
        let group: Vec<_> = of_prime.iter().zip(&of_five).map(|(one, other)| one ^ other).collect();
        let own = hash(&[&group, &hash(&[b"Pair-Setup"]), salt, &public, theirs, &shared]);
        let theirs = hash(&[&public, &own, &shared]);
        Some(Self { public, own, theirs, shared })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_values_come_in_pieces() {
        let long: Vec<u8> = (0..600).map(|index| index as u8).collect();
        let bytes = pack(&[(tag::KEY, &long), (tag::STEP, &[2])]);
        assert_eq!(bytes.len(), 600 + 3 * 2 + 3);
        let parts = Parts::read(&bytes);
        assert_eq!(parts.get(tag::KEY), Some(&long[..]));
        assert_eq!(parts.get(tag::STEP), Some(&[2][..]));
        assert!(matches!(parts.need(tag::SALT), Err(Refusal::Stranger(_))));
    }

    fn bytes(text: &str) -> Vec<u8> {
        let digits: Vec<_> = text.chars().filter_map(|digit| Some(digit.to_digit(16)? as u8)).collect();
        digits.chunks(2).map(|both| both[0] << 4 | both[1]).collect()
    }

    /// Against what `srptools` for Python makes of the same numbers.
    #[test]
    fn both_come_to_the_same_result_with_the_same_code() {
        let theirs = bytes(
            "efca233327c5abe98a2bd78aebbdd41f4dc09377c5dc4f26eb7a9a20dadd248e3630b7c126d9ae091971c1fddb48966e272b\
         3d7cd91b0e2efba97b85acfa60f889509a05e9651e6330735c67d4f125565bfd7fc0c6e4a04fe62aee666ac4a82884811bbd\
         c1e0cc05cb820e9f3883009c70bbb43452c536dd9a136583494d25d0728375a22bdf303215c8f176600836853e7c812fc71b\
         b684c4a3add55338048ecde201c12e22e9f74be3c588db1ee9e4f06ef48044c19a3d44d502e63dd34adb4e1afee90795826d\
         7845faa8d4b1cc8e409f14dda518ab5dd7dae396ccf71d544382946961c7bde6e500307cd6f74af17bf009d47784a0cb2cd2\
         db28d3fd19ec7f6f0dc645336d9dbdff5ae26aa74b9b020bacb443ab64f7375203c9eef4ed6bece7ee8c5da605ea0ef5e270\
         eac67c512863a39a4bddbcb444de08cd51e2f57f413bad7dbcdac9a6e8276bd929d0458879eecfe021cede3c803851ceebcf\
         35a04d9ce8e0c7a1acaadeac5154a8230d7e91660a026d815affda14a94c1f01e24b",
        );
        let salt = bytes("0102030405060708090a0b0c0d0e0f10");
        let proof = Proof::new(&[5; 32], &salt, &theirs, "1234").unwrap();
        let own = "0af3f965471ece5cb690553e59629329a124705b9c57958600b814d6226db50ab969163514538b9bb15e3a770ff73eac27a6\
         fd955f72136f56837e09103ab275";
        let answer = "90369a7c776fde10ec535e094cbe023c036de8668452490efd043d35cfa25c169b952e05076bc84592aaec17f06d9b885357\
         ff75603ea01c8f0b9e77fd7329e0";
        assert_eq!((proof.own, proof.theirs), (bytes(own), bytes(answer)));
        assert_ne!(Proof::new(&[5; 32], &salt, &theirs, "1235").unwrap().own, bytes(own));
        assert!(Proof::new(&[5; 32], &salt, &[0], "1234").is_none());
    }

    #[test]
    fn half_an_answer_is_no_trouble() {
        assert_eq!(Parts::read(&[3, 200, 1, 2]).get(tag::KEY), Some(&[1, 2][..]));
        assert!(Parts::read(&[3]).get(tag::KEY).is_none());
    }
}
