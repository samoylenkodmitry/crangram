//! Pure-Rust H.264 Constrained Baseline (`profile_idc=66`) `I_PCM` Annex-B intra encoder.
//!
//! Downscales arbitrary RGB/RGBA/NV12 camera frames to `160x120` (10x8 macroblocks with bottom crop)
//! and emits spec-compliant SPS + PPS + IDR `I_PCM` NAL units decodable by every hardware and
//! software H.264 decoder (MediaCodec, VideoToolbox, OpenH264).

const ENC_WIDTH: usize = 160;
const ENC_HEIGHT: usize = 120;
const MB_COLS: usize = ENC_WIDTH / 16; // 10
const MB_ROWS: usize = ENC_HEIGHT.div_ceil(16); // 8 (128px coded, cropped by 8px bottom)
const CODED_HEIGHT: usize = MB_ROWS * 16; // 128

/// Pure-Rust H.264 Baseline `I_PCM` encoder targeting `160x120` low-latency video calls.
#[derive(Debug, Default)]
pub struct BaselineH264Encoder {
    idr_pic_id: u32,
    y_plane: Vec<u8>,
    u_plane: Vec<u8>,
    v_plane: Vec<u8>,
}

impl BaselineH264Encoder {
    /// Creates a new `160x120` H.264 Constrained Baseline `I_PCM` encoder.
    #[must_use]
    pub fn new() -> Self {
        Self {
            idr_pic_id: 0,
            y_plane: vec![16; ENC_WIDTH * CODED_HEIGHT],
            u_plane: vec![128; (ENC_WIDTH / 2) * (CODED_HEIGHT / 2)],
            v_plane: vec![128; (ENC_WIDTH / 2) * (CODED_HEIGHT / 2)],
        }
    }

    /// Encodes an RGBA8 frame (`src_w x src_h`) into an Annex-B H.264 IDR access unit (SPS+PPS+IDR).
    pub fn encode_rgba(&mut self, rgba: &[u8], src_w: u32, src_h: u32) -> Vec<u8> {
        let sw = (src_w as usize).max(1);
        let sh = (src_h as usize).max(1);
        if rgba.len() < sw.saturating_mul(sh).saturating_mul(4) {
            return Vec::new();
        }
        self.fill_yuv420_from_rgba(rgba, sw, sh);
        self.encode_current_planes()
    }

    fn fill_yuv420_from_rgba(&mut self, rgba: &[u8], sw: usize, sh: usize) {
        for dy in 0..CODED_HEIGHT {
            let sy = (dy.min(ENC_HEIGHT - 1) * sh) / ENC_HEIGHT;
            let row_off = dy * ENC_WIDTH;
            for dx in 0..ENC_WIDTH {
                let sx = (dx * sw) / ENC_WIDTH;
                let idx = (sy * sw + sx) * 4;
                let r = i32::from(rgba[idx]);
                let g = i32::from(rgba[idx + 1]);
                let b = i32::from(rgba[idx + 2]);
                let y = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
                self.y_plane[row_off + dx] = y.clamp(16, 235) as u8;
            }
        }
        let cw = ENC_WIDTH / 2;
        let ch = CODED_HEIGHT / 2;
        for cy in 0..ch {
            let dy = (cy * 2).min(ENC_HEIGHT - 1);
            let sy = (dy * sh) / ENC_HEIGHT;
            let c_row = cy * cw;
            for cx in 0..cw {
                let sx = ((cx * 2) * sw) / ENC_WIDTH;
                let idx = (sy * sw + sx) * 4;
                let r = i32::from(rgba[idx]);
                let g = i32::from(rgba[idx + 1]);
                let b = i32::from(rgba[idx + 2]);
                let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                self.u_plane[c_row + cx] = u.clamp(16, 240) as u8;
                self.v_plane[c_row + cx] = v.clamp(16, 240) as u8;
            }
        }
    }

    fn encode_current_planes(&mut self) -> Vec<u8> {
        let mut out = Vec::with_capacity(MB_COLS * MB_ROWS * 392 + 128);
        append_nal(&mut out, 0x67, &build_sps_rbsp());
        append_nal(&mut out, 0x68, &build_pps_rbsp());

        let idr_id = self.idr_pic_id;
        self.idr_pic_id = (self.idr_pic_id + 1) & 0xFFFF;

        let mut bw = BitWriter::with_capacity(MB_COLS * MB_ROWS * 390 + 32);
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

        let cw = ENC_WIDTH / 2;
        for mb_y in 0..MB_ROWS {
            for mb_x in 0..MB_COLS {
                bw.write_ue(25); // mb_type = I_PCM
                bw.align_zero();
                for row in 0..16 {
                    let off = (mb_y * 16 + row) * ENC_WIDTH + mb_x * 16;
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

fn build_sps_rbsp() -> Vec<u8> {
    let mut bw = BitWriter::with_capacity(32);
    bw.write_bits(66, 8); // profile_idc = 66 (Baseline)
    bw.write_bits(0xC0, 8); // constraint_set0=1, constraint_set1=1 (Constrained Baseline)
    bw.write_bits(30, 8); // level_idc = 30 (3.0)
    bw.write_ue(0); // seq_parameter_set_id = 0
    bw.write_ue(0); // log2_max_frame_num_minus4 = 0
    bw.write_ue(2); // pic_order_cnt_type = 2
    bw.write_ue(1); // max_num_ref_frames = 1
    bw.write_bit(false); // gaps_in_frame_num_value_allowed_flag = 0
    bw.write_ue((MB_COLS - 1) as u32); // pic_width_in_mbs_minus1 = 9 (160px)
    bw.write_ue((MB_ROWS - 1) as u32); // pic_height_in_map_units_minus1 = 7 (128px)
    bw.write_bit(true); // frame_mbs_only_flag = 1
    bw.write_bit(true); // direct_8x8_inference_flag = 1
    bw.write_bit(true); // frame_cropping_flag = 1 (crop bottom 8px -> 120px)
    bw.write_ue(0); // frame_crop_left_offset
    bw.write_ue(0); // frame_crop_right_offset
    bw.write_ue(0); // frame_crop_top_offset
    bw.write_ue(4); // frame_crop_bottom_offset (4 * CropUnitY(2) = 8px)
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
