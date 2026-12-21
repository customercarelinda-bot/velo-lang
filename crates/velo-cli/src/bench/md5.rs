//! MD5 for reproducible benchmark output checks. Never used for authentication.
const K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

pub fn digest(data: &[u8]) -> String {
    let mut state = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    let mut blocks = data.chunks_exact(64);
    let mut tail = [0u8; 128];
    let len = blocks.remainder().len();
    tail[..len].copy_from_slice(blocks.remainder());
    tail[len] = 0x80;
    let end = if len >= 56 { 128 } else { 64 };
    tail[end - 8..end].copy_from_slice(&((data.len() as u64) * 8).to_le_bytes());
    for block in blocks.by_ref().chain(tail[..end].chunks_exact(64)) {
        let words: [u32; 16] = std::array::from_fn(|i| {
            u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().unwrap())
        });
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (f, g, s) = match i / 16 {
                0 => ((b & c) | (!b & d), i, [7, 12, 17, 22]),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16, [5, 9, 14, 20]),
                2 => (b ^ c ^ d, (3 * i + 5) % 16, [4, 11, 16, 23]),
                _ => (c ^ (b | !d), (7 * i) % 16, [6, 10, 15, 21]),
            };
            let t = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(words[g]);
            (a, b, c, d) = (d, b.wrapping_add(t.rotate_left(s[i % 4])), b, c);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
    state.map(|x| format!("{:08x}", x.swap_bytes())).join("")
}

#[test]
fn standard_vectors_and_padding_boundary() {
    assert_eq!(digest(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(digest(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(digest(&[b'a'; 56]), "3b0c8ac703f828b04c6c197006d17218");
    assert_eq!(digest(&[b'a'; 1000]), "cabe45dcc9ae5b66ba86600cca6b8ba8");
}
