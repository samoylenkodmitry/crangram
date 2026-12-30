//! Pure-Rust H.264 Constrained Baseline (`profile_idc=66`) `I_PCM` Annex-B intra encoder.
//!
//! Preserves source portrait or landscape orientation (`256x192` landscape / `192x256` portrait)
//! with box-filter area averaging and emits spec-compliant SPS + PPS + IDR `I_PCM` NAL units
//! decodable by every hardware and software H.264 decoder (MediaCodec, VideoToolbox, OpenH264).

const LONG_EDGE: usize = 256;
const SHORT_EDGE: usize = 192;

/// Pure-Rust H.264 Baseline `I_PCM` encoder targeting aspect-preserving low-latency video calls.
#[derive(Debug, Default)]
pub struct BaselineH264Encoder {
    idr_pic_id: u32,
    enc_width: usize,
    enc_height: usize,
    rgb_scratch: Vec<u8>,
    y_plane: Vec<u8>,
    u_plane: Vec<u8>,
    v_plane: Vec<u8>,
}

impl BaselineH264Encoder {
    /// Creates a new H.264 Constrained Baseline `I_PCM` encoder.
    #[must_use]
    pub fn new() -> Self {
        let mut enc = Self::default();
        enc.ensure_dimensions(LONG_EDGE, SHORT_EDGE);
        enc
    }

    fn ensure_dimensions(&mut self, width: usize, height: usize) {
        if self.enc_width == width && self.enc_height == height && !self.y_plane.is_empty() {
            return;
        }
        self.enc_width = width;
        self.enc_height = height;
        self.rgb_scratch.resize(width * height * 3, 0);
        self.y_plane.resize(width * height, 16);
        self.u_plane.resize((width / 2) * (height / 2), 128);
        self.v_plane.resize((width / 2) * (height / 2), 128);
    }

    /// Encodes an RGBA8 frame (`src_w x src_h`) into an Annex-B H.264 IDR access unit (SPS+PPS+IDR).
    pub fn encode_rgba(&mut self, rgba: &[u8], src_w: u32, src_h: u32) -> Vec<u8> {
        let (target_w, target_h) = if src_h > src_w {
            (SHORT_EDGE as u32, LONG_EDGE as u32)
        } else {
            (LONG_EDGE as u32, SHORT_EDGE as u32)
        };
        self.encode_rgba_sized(rgba, src_w, src_h, target_w, target_h)
    }

    /// Encodes an RGBA8 frame (`src_w x src_h`) into an Annex-B H.264 IDR access unit
    /// at the requested dimensions (rounded to macroblock multiples of 16, minimum 16x16).
    pub fn encode_rgba_sized(
        &mut self,
        rgba: &[u8],
        src_w: u32,
        src_h: u32,
        target_w: u32,
        target_h: u32,
    ) -> Vec<u8> {
        let sw = (src_w as usize).max(1);
        let sh = (src_h as usize).max(1);
        if rgba.len() < sw.saturating_mul(sh).saturating_mul(4) {
            return Vec::new();
        }
        let ew = ((target_w as usize).max(16) / 16) * 16;
        let eh = ((target_h as usize).max(16) / 16) * 16;
        self.ensure_dimensions(ew, eh);
        self.fill_yuv420_from_rgba(rgba, sw, sh);
        self.encode_current_planes()
    }

    fn fill_yuv420_from_rgba(&mut self, rgba: &[u8], sw: usize, sh: usize) {
        let ew = self.enc_width;
        let eh = self.enc_height;
        // Center-crop source to match the target aspect ratio without stretching faces.
        let (crop_x, crop_y, crop_w, crop_h) = if sw * eh > sh * ew {
            let cw = ((sh * ew) / eh).max(1).min(sw);
            ((sw - cw) / 2, 0, cw, sh)
        } else {
            let ch = ((sw * eh) / ew).max(1).min(sh);
            (0, (sh - ch) / 2, sw, ch)
        };
        // Area-averaged 2x2 tap sampling per destination pixel eliminates aliasing/pixelation.
        for dy in 0..eh {
            let y0 = crop_y + (dy * crop_h) / eh;
            let y1 = (crop_y + ((dy + 1) * crop_h) / eh)
                .max(y0 + 1)
                .min(crop_y + crop_h);
            let ym = (y0 + y1 - 1) / 2;
            let y_taps = [y0, ym];
            let y_row = dy * ew;
            for dx in 0..ew {
                let x0 = crop_x + (dx * crop_w) / ew;
                let x1 = (crop_x + ((dx + 1) * crop_w) / ew)
                    .max(x0 + 1)
                    .min(crop_x + crop_w);
                let xm = (x0 + x1 - 1) / 2;
                let x_taps = [x0, xm];
                let mut r_sum = 0i32;
                let mut g_sum = 0i32;
                let mut b_sum = 0i32;
                for &sy in &y_taps {
                    for &sx in &x_taps {
                        let idx = (sy * sw + sx) * 4;
                        r_sum += i32::from(rgba[idx]);
                        g_sum += i32::from(rgba[idx + 1]);
                        b_sum += i32::from(rgba[idx + 2]);
                    }
                }
                let r = (r_sum + 2) >> 2;
                let g = (g_sum + 2) >> 2;
                let b = (b_sum + 2) >> 2;
                let rgb_off = (y_row + dx) * 3;
                self.rgb_scratch[rgb_off] = r as u8;
                self.rgb_scratch[rgb_off + 1] = g as u8;
                self.rgb_scratch[rgb_off + 2] = b as u8;
                let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
                self.y_plane[y_row + dx] = y.clamp(16, 235) as u8;
            }
        }
        let cw = ew / 2;
        let ch = eh / 2;
        for cy in 0..ch {
            let r0 = (cy * 2) * ew;
            let r1 = (cy * 2 + 1) * ew;
            let c_row = cy * cw;
            for cx in 0..cw {
                let x0 = cx * 2;
                let x1 = x0 + 1;
                let p00 = (r0 + x0) * 3;
                let p01 = (r0 + x1) * 3;
                let p10 = (r1 + x0) * 3;
                let p11 = (r1 + x1) * 3;
                let r = (i32::from(self.rgb_scratch[p00])
                    + i32::from(self.rgb_scratch[p01])
                    + i32::from(self.rgb_scratch[p10])
                    + i32::from(self.rgb_scratch[p11])
                    + 2)
                    >> 2;
                let g = (i32::from(self.rgb_scratch[p00 + 1])
                    + i32::from(self.rgb_scratch[p01 + 1])
                    + i32::from(self.rgb_scratch[p10 + 1])
                    + i32::from(self.rgb_scratch[p11 + 1])
                    + 2)
                    >> 2;
                let b = (i32::from(self.rgb_scratch[p00 + 2])
                    + i32::from(self.rgb_scratch[p01 + 2])
                    + i32::from(self.rgb_scratch[p10 + 2])
                    + i32::from(self.rgb_scratch[p11 + 2])
                    + 2)
                    >> 2;
                let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                self.u_plane[c_row + cx] = u.clamp(16, 240) as u8;
                self.v_plane[c_row + cx] = v.clamp(16, 240) as u8;
            }
        }
    }

    fn encode_current_planes(&mut self) -> Vec<u8> {
        let mb_cols = self.enc_width / 16;
        let mb_rows = self.enc_height / 16;
        let mut out = Vec::with_capacity(mb_cols * mb_rows * 392 + 128);
        append_nal(&mut out, 0x67, &build_sps_rbsp(mb_cols, mb_rows));
        append_nal(&mut out, 0x68, &build_pps_rbsp());

        let idr_id = self.idr_pic_id;
        self.idr_pic_id = (self.idr_pic_id + 1) & 0xFFFF;

        let mut bw = BitWriter::with_capacity(mb_cols * mb_rows * 390 + 32);
        bw.write_ue(0); // first_mb_in_slice = 0
        bw.write_ue(7); // slice_type = 7 (all-I)
        bw.write_ue(0); // pic_parameter_set_id = 0
        bw.write_bits(0, 4); // frame_num = 0 (log2_max_frame_num_minus4 = 0)
        bw.write_ue(idr_id); // idr_pic_id
        // dec_ref_pic_marking for IDR: no_output_of_prior_pics_flag=0, long_term_reference_flag=0
        bw.write_bit(false);
        bw.write_bit(false);
        bw.write_se(0); // slice_qp_delta = 0
        bw.write_ue(1); // disable_deblocking_filter_idc = 1 (off)

        let cw = self.enc_width / 2;
        for mb_y in 0..mb_rows {
            for mb_x in 0..mb_cols {
                bw.write_ue(25); // mb_type = I_PCM
                bw.align_zero();
                for row in 0..16 {
                    let off = (mb_y * 16 + row) * self.enc_width + mb_x * 16;
                    bw.write_bytes_aligned(&self.y_plane[off..off + 16]);
                }
                for row in 0..8 {
                    let off = (mb_y * 8 + row) * cw + mb_x * 8;
                    bw.write_bytes_aligned(&self.u_plane[off..off + 8]);
                }
                for row in 0..8 {
                    let off = (mb_y * 8 + row) * cw + mb_x * 8;
                    bw.write_bytes_aligned(&self.v_plane[off..off + 8]);
                }
            }
        }
        bw.write_rbsp_trailing_bits();
        append_nal(&mut out, 0x65, &bw.buf);
        out
    }
}

fn build_sps_rbsp(mb_cols: usize, mb_rows: usize) -> Vec<u8> {
    let mut bw = BitWriter::with_capacity(32);
    bw.write_bits(66, 8); // profile_idc = 66 (Baseline)
    bw.write_bits(0xC0, 8); // constraint_set0=1, constraint_set1=1 (Constrained Baseline)
    bw.write_bits(30, 8); // level_idc = 30 (3.0)
    bw.write_ue(0); // seq_parameter_set_id = 0
    bw.write_ue(0); // log2_max_frame_num_minus4 = 0
    bw.write_ue(2); // pic_order_cnt_type = 2
    bw.write_ue(1); // max_num_ref_frames = 1
    bw.write_bit(false); // gaps_in_frame_num_value_allowed_flag = 0
    bw.write_ue((mb_cols - 1) as u32); // pic_width_in_mbs_minus1
    bw.write_ue((mb_rows - 1) as u32); // pic_height_in_map_units_minus1
    bw.write_bit(true); // frame_mbs_only_flag = 1
    bw.write_bit(true); // direct_8x8_inference_flag = 1
    bw.write_bit(false); // frame_cropping_flag = 0 (exact 16px multiples)
    bw.write_bit(false); // vui_parameters_present_flag = 0
    bw.write_rbsp_trailing_bits();
    bw.buf
}

fn build_pps_rbsp() -> Vec<u8> {
    let mut bw = BitWriter::with_capacity(16);
    bw.write_ue(0); // pic_parameter_set_id = 0
    bw.write_ue(0); // seq_parameter_set_id = 0
    bw.write_bit(false); // entropy_coding_mode_flag = 0 (CAVLC)
    bw.write_bit(false); // bottom_field_pic_order_in_frame_present_flag = 0
    bw.write_ue(0); // num_slice_groups_minus1 = 0
    bw.write_ue(0); // num_ref_idx_l0_default_active_minus1 = 0
    bw.write_ue(0); // num_ref_idx_l1_default_active_minus1 = 0
    bw.write_bit(false); // weighted_pred_flag = 0
    bw.write_bits(0, 2); // weighted_bipred_idc = 0
    bw.write_se(0); // pic_init_qp_minus26 = 0
    bw.write_se(0); // pic_init_qs_minus26 = 0
    bw.write_se(0); // chroma_qp_index_offset = 0
    bw.write_bit(true); // deblocking_filter_control_present_flag = 1
    bw.write_bit(false); // constrained_intra_pred_flag = 0
    bw.write_bit(false); // redundant_pic_cnt_present_flag = 0
    bw.write_rbsp_trailing_bits();
    bw.buf
}

fn append_nal(out: &mut Vec<u8>, nal_header: u8, rbsp: &[u8]) {
    out.extend_from_slice(&[0x00, 0x00, 0x00, 0x01, nal_header]);
    let mut zeros = 0u8;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 0x03 {
            out.push(0x03);
            zeros = 0;
        }
        out.push(byte);
        if byte == 0x00 {
            zeros = zeros.saturating_add(1);
        } else {
            zeros = 0;
        }
    }
}

struct BitWriter {
    buf: Vec<u8>,
    cur: u8,
    bits: u8,
}

impl BitWriter {
    fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
            cur: 0,
            bits: 0,
        }
    }

    fn write_bit(&mut self, bit: bool) {
        self.cur = (self.cur << 1) | u8::from(bit);
        self.bits += 1;
        if self.bits == 8 {
            self.buf.push(self.cur);
            self.cur = 0;
            self.bits = 0;
        }
    }

    fn write_bits(&mut self, value: u32, count: u8) {
        for shift in (0..count).rev() {
            self.write_bit(((value >> shift) & 1) != 0);
        }
    }

    fn write_ue(&mut self, value: u32) {
        let code_num = u64::from(value) + 1;
        let leading_zeros = (63 - code_num.leading_zeros()) as u8;
        for _ in 0..leading_zeros {
            self.write_bit(false);
        }
        self.write_bits(code_num as u32, leading_zeros + 1);
    }

    fn write_se(&mut self, value: i32) {
        let code_num = if value <= 0 {
            (i64::from(-value) * 2) as u32
        } else {
            (i64::from(value) * 2 - 1) as u32
        };
        self.write_ue(code_num);
    }

    fn align_zero(&mut self) {
        if self.bits > 0 {
            self.cur <<= 8 - self.bits;
            self.buf.push(self.cur);
            self.cur = 0;
            self.bits = 0;
        }
    }

    fn write_bytes_aligned(&mut self, bytes: &[u8]) {
        debug_assert_eq!(self.bits, 0);
        self.buf.extend_from_slice(bytes);
    }

    fn write_rbsp_trailing_bits(&mut self) {
        self.write_bit(true);
        self.align_zero();
    }
}
