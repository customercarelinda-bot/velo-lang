//! Compile this Rust-only ABI oracle as a temporary shared library.
#[derive(Clone,Copy)]
#[repr(C)]
pub struct Pair { left:i32, right:f32 }
#[repr(C)]
pub struct Packet { code: i8, pad: i16, pair: Pair, weight: f64, mode:i32 }
#[unsafe(no_mangle)]
pub extern "C" fn adjust(mut value:Pair, by: i16)->Pair {
    value.left += i32::from(by);
    value.right *= 2.0;
    value
}
#[unsafe(no_mangle)]
pub extern "C" fn transform(mut packet: Packet, other:&Pair, out:&mut Pair)->Packet {
    out.left = packet.pair.left + other.left;
    out.right = packet.pair.right + other.right;
    packet.weight += f64::from(packet.code) + f64::from(packet.pad);
    packet.mode ^= 1;
    packet
}
#[unsafe(no_mangle)]
pub extern "C" fn next_mode(x:i32)->i32 { x ^ 1 }
#[unsafe(no_mangle)]
pub extern "C" fn scale(x:f32)->f32 {x*1.5}
