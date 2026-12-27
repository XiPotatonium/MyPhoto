use serde::{Deserialize, Serialize};

/// Request payload for writing EXIF fields to an image file.
/// All fields are optional; only non-None fields will be written.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExifWriteRequest {
    pub datetime: Option<String>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub focal_length: Option<f32>,
    pub focal_length_35mm: Option<u16>,
    /// 批量按各图物理焦距 × 画幅系数计算并写入 `FocalLengthIn35mmFilm`（仅在 `focal_length_35mm` 为空时生效）
    pub focal_length_crop_factor: Option<f32>,
    /// 画幅代号（如 `135`、`6x6`、`6x4.5`、`135W`），结构化写入 EXIF `UserComment`
    pub film_format: Option<String>,
    /// 胶卷型号（如 `Kodak Portra 400`），结构化写入 EXIF `UserComment`
    pub film_stock: Option<String>,
    pub shutter_speed: Option<String>,
    pub aperture: Option<f32>,
    pub iso: Option<u32>,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    pub rating: Option<u8>,
}

impl ExifWriteRequest {
    /// 判断是否包含至少一个需要写入的 EXIF 字段（不含仅用于计算的 `focal_length_crop_factor`）。
    pub fn has_direct_fields(&self) -> bool {
        self.datetime.is_some()
            || self.camera_make.is_some()
            || self.camera_model.is_some()
            || self.lens_model.is_some()
            || self.focal_length.is_some()
            || self.focal_length_35mm.is_some()
            || self.film_format.is_some()
            || self.film_stock.is_some()
            || self.shutter_speed.is_some()
            || self.aperture.is_some()
            || self.iso.is_some()
            || (self.gps_latitude.is_some() && self.gps_longitude.is_some())
            || self.rating.is_some()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExifInfo {
    pub datetime: Option<String>,
    pub gps_latitude: Option<f64>,
    pub gps_longitude: Option<f64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_model: Option<String>,
    pub focal_length: Option<f32>,
    pub focal_length_35mm: Option<u16>,
    /// 从 EXIF 焦平面分辨率推算出的标准画幅裁切系数（仅作为无 `focal_length_35mm` 且机型未命中时的兜底）
    pub focal_plane_crop_factor: Option<f32>,
    /// 从 EXIF `UserComment` 解析出的画幅代号（如 `135`、`6x6`、`6x4.5`、`135W`）
    pub film_format: Option<String>,
    /// 从 EXIF `UserComment` 解析出的胶卷型号（如 `Kodak Portra 400`）
    pub film_stock: Option<String>,
    pub shutter_speed: Option<String>,
    pub aperture: Option<f32>,
    pub iso: Option<u32>,
    pub rating: Option<u8>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub orientation: Option<u16>,
    pub file_created_time: Option<String>,
}

