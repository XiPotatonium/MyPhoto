use serde::{Deserialize, Serialize};

/// 胶片源输入模式：
/// - `Positive`：已反相的扫描正片 / 普通照片（TIF/BMP/JPG/已反相 3F）
/// - `NegativeLinear`：未反相的 16-bit 线性负片扫描原片（例如 FlexColor 3F 原始负片扫描）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FilmMode {
    #[default]
    Positive,
    NegativeLinear,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurvePoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilmParams {
    #[serde(default)]
    pub mode: FilmMode,
    /// 负片片基线性 RGB 采样（仅 `NegativeLinear` 下生效），默认 [1, 1, 1]
    #[serde(default = "default_rgb_one")]
    pub base_rgb: [f32; 3],
}

impl Default for FilmParams {
    fn default() -> Self {
        Self {
            mode: FilmMode::Positive,
            base_rgb: [1.0, 1.0, 1.0],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HdrParams {
    /// 是否启用 HDR 预览/高光扩展输出。
    /// - 源图为 Ultra HDR JPG 时：true 表示保留原图 HDR 动态范围，false 表示软限幅为 SDR；
    /// - 源图为胶片 SDR（16-bit TIF / 3F / BMP / 普通 JPG）时：true 表示实时按 Lightroom 标定曲线延展高光。
    #[serde(default)]
    pub enabled: bool,
    /// HDR 高光扩展强度（0.0..=2.0；1.0 对应既有 `hdr_service` 的 +0.95 stop 标定曲线）
    #[serde(default = "default_one")]
    pub strength: f32,
    /// 允许的最大 HDR headroom 上限（stops，0.5..=4.0）
    #[serde(default = "default_headroom")]
    pub headroom: f32,
}

impl Default for HdrParams {
    fn default() -> Self {
        Self {
            enabled: false,
            strength: 1.0,
            headroom: 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WhiteBalanceParams {
    /// 相对色温（-100..=100，负值偏冷蓝、正值偏暖黄）
    #[serde(default)]
    pub temperature: f32,
    /// 相对色调（-100..=100，负值偏绿、正值偏品红）
    #[serde(default)]
    pub tint: f32,
    /// 吸管中性灰采样产生的残余线性增益补偿（按 G 归一），默认 [1, 1, 1]
    #[serde(default = "default_rgb_one")]
    pub gain_rgb: [f32; 3],
}

impl Default for WhiteBalanceParams {
    fn default() -> Self {
        Self {
            temperature: 0.0,
            tint: 0.0,
            gain_rgb: [1.0, 1.0, 1.0],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToneParams {
    /// 曝光补偿（-5.0..=5.0 EV）
    #[serde(default)]
    pub exposure: f32,
    /// 对比度（-100..=100）
    #[serde(default)]
    pub contrast: f32,
    /// 高光（-100..=100，基于局部亮度蒙版）
    #[serde(default)]
    pub highlights: f32,
    /// 阴影（-100..=100，基于局部亮度蒙版）
    #[serde(default)]
    pub shadows: f32,
    /// 白色色阶（-100..=100）
    #[serde(default)]
    pub whites: f32,
    /// 黑色色阶（-100..=100）
    #[serde(default)]
    pub blacks: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ColorParams {
    /// OKLab 自然饱和度（-100..=100）
    #[serde(default)]
    pub vibrance: f32,
    /// OKLab 饱和度（-100..=100）
    #[serde(default)]
    pub saturation: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurveParams {
    /// 主 RGB 曲线保持色相（按亮度比例映射，防止加反差导致过饱和）
    #[serde(default = "default_true")]
    pub preserve_hue: bool,
    #[serde(default = "default_curve")]
    pub rgb: Vec<CurvePoint>,
    #[serde(default = "default_curve")]
    pub red: Vec<CurvePoint>,
    #[serde(default = "default_curve")]
    pub green: Vec<CurvePoint>,
    #[serde(default = "default_curve")]
    pub blue: Vec<CurvePoint>,
}

impl Default for CurveParams {
    fn default() -> Self {
        Self {
            preserve_hue: true,
            rgb: default_curve(),
            red: default_curve(),
            green: default_curve(),
            blue: default_curve(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GeometryParams {
    /// 顺时针 90° 旋转次数（0..=3）
    #[serde(default)]
    pub rotate90: u8,
    /// 水平拉直微调角度（-45.0..=45.0 度）
    #[serde(default)]
    pub straighten: f32,
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    /// 归一化裁切框（null 表示整图不裁切）
    #[serde(default)]
    pub crop: Option<CropRect>,
}

/// 完整的非破坏编辑参数（与前端 `src/editor/types.ts` 严格同构）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditParams {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub film: FilmParams,
    #[serde(default)]
    pub hdr: HdrParams,
    #[serde(default)]
    pub wb: WhiteBalanceParams,
    #[serde(default)]
    pub tone: ToneParams,
    #[serde(default)]
    pub color: ColorParams,
    #[serde(default)]
    pub curve: CurveParams,
    #[serde(default)]
    pub geometry: GeometryParams,
}

impl Default for EditParams {
    fn default() -> Self {
        Self {
            schema: 1,
            film: FilmParams::default(),
            hdr: HdrParams::default(),
            wb: WhiteBalanceParams::default(),
            tone: ToneParams::default(),
            color: ColorParams::default(),
            curve: CurveParams::default(),
            geometry: GeometryParams::default(),
        }
    }
}

impl EditParams {
    /// 判断是否为完全未修改的恒等状态（此时 sidecar 中不保留冗余条目）。
    pub fn is_identity(&self, source_is_hdr: bool) -> bool {
        let eps = 1e-4f32;
        let near = |a: f32, b: f32| (a - b).abs() <= eps;
        let near3 = |a: [f32; 3], b: [f32; 3]| {
            near(a[0], b[0]) && near(a[1], b[1]) && near(a[2], b[2])
        };
        let is_id_curve = |pts: &[CurvePoint]| {
            pts.len() == 2
                && near(pts[0].x, 0.0)
                && near(pts[0].y, 0.0)
                && near(pts[1].x, 1.0)
                && near(pts[1].y, 1.0)
        };

        let hdr_default = if source_is_hdr {
            self.hdr.enabled && near(self.hdr.strength, 1.0) && near(self.hdr.headroom, 2.0)
        } else {
            !self.hdr.enabled
        };

        let crop_default = match self.geometry.crop {
            None => true,
            Some(c) => near(c.x, 0.0) && near(c.y, 0.0) && near(c.w, 1.0) && near(c.h, 1.0),
        };

        self.film.mode == FilmMode::Positive
            && near3(self.film.base_rgb, [1.0, 1.0, 1.0])
            && hdr_default
            && near(self.wb.temperature, 0.0)
            && near(self.wb.tint, 0.0)
            && near3(self.wb.gain_rgb, [1.0, 1.0, 1.0])
            && near(self.tone.exposure, 0.0)
            && near(self.tone.contrast, 0.0)
            && near(self.tone.highlights, 0.0)
            && near(self.tone.shadows, 0.0)
            && near(self.tone.whites, 0.0)
            && near(self.tone.blacks, 0.0)
            && near(self.color.vibrance, 0.0)
            && near(self.color.saturation, 0.0)
            && is_id_curve(&self.curve.rgb)
            && is_id_curve(&self.curve.red)
            && is_id_curve(&self.curve.green)
            && is_id_curve(&self.curve.blue)
            && (self.geometry.rotate90 % 4 == 0)
            && near(self.geometry.straighten, 0.0)
            && !self.geometry.flip_h
            && !self.geometry.flip_v
            && crop_default
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    UltraHdrJpg,
    Jpg,
    Tiff16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub source_path: String,
    pub output_path: Option<String>,
    pub format: ExportFormat,
    /// JPEG 质量（1..=100，默认 94）
    pub quality: Option<u8>,
    pub params: EditParams,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub source_path: String,
    pub output_path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub success: bool,
    pub error: Option<String>,
}

fn default_schema() -> u32 {
    1
}
fn default_one() -> f32 {
    1.0
}
fn default_headroom() -> f32 {
    2.0
}
fn default_true() -> bool {
    true
}
fn default_rgb_one() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
fn default_curve() -> Vec<CurvePoint> {
    vec![
        CurvePoint { x: 0.0, y: 0.0 },
        CurvePoint { x: 1.0, y: 1.0 },
    ]
}
