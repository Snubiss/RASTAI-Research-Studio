//! Model estimates the daemon and the node share (contracts 6.6 `model.inspect`, "Fits per GPU"; layout
//! rust-node-gateway-proto.md 7.8). One constant, so `model.inspect`'s fit and the node's lease estimate of an
//! Inspectable load never drift apart.

/// The activations and buffers of an Inspectable load, as a share of the weights' bytes (layout 7.8).
pub const INSPECTABLE_OVERHEAD_PERCENT: u64 = 15;
const PERCENT: u128 = 100;

/// The VRAM an Inspectable load of weights of `size_bytes` needs, without its KV cache: the weights at the dtype they
/// are stored in plus `INSPECTABLE_OVERHEAD_PERCENT`, rounded up. Computed in 128 bits, so no size overflows; a sum past
/// `u64::MAX` is `u64::MAX`.
pub fn inspectable_vram_bytes(size_bytes: u64) -> u64 {
    let size = u128::from(size_bytes);
    let overhead = (size * u128::from(INSPECTABLE_OVERHEAD_PERCENT)).div_ceil(PERCENT);
    u64::try_from(size + overhead).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overhead_is_fifteen_percent_rounded_up() {
        assert_eq!(inspectable_vram_bytes(0), 0);
        assert_eq!(inspectable_vram_bytes(100), 115);
        assert_eq!(inspectable_vram_bytes(1), 2, "rounded up");
        assert_eq!(inspectable_vram_bytes(2_000_000_000), 2_300_000_000);
        assert_eq!(inspectable_vram_bytes(u64::MAX), u64::MAX);
    }
}
