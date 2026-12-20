//! 全尺寸 `wgpu` 离屏分块导出服务（与前端 WebGPU 预览物理共享同一份 WGSL）。
//!
//! 特点：
//! - 惰性初始化单一全局 `wgpu::Device`（Windows DX12/Vulkan，macOS 原生 Metal）；
//! - 跑完全同一份 `shared/shaders/blur_luma.wgsl` 与 `shared/shaders/develop.wgsl`；
//! - 输出按 2048×2048 分块渲染并回读，单张 400MB 中画幅 3F/16-bit TIF 也不爆显存；
//! - 支持三种导出格式：`UltraHdrJpg`（复用 `hdr_service` 封装）、`Jpg`（带 Display P3 ICC + EXIF）、
//!   `Tiff16`（无损 16-bit RGB TIFF + Display P3 ICC）。

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use half::f16;
use rayon::prelude::*;

use crate::error::AppError;
use crate::models::edit::{EditParams, ExportFormat, ExportRequest, ExportResult, FilmMode};
use crate::services::edit_math::{
    self, BlurUniforms, CURVE_LUT_SIZE, DevelopUniforms,
};
use crate::services::edit_source_service::{self, FullLinearImage, srgb_oetf};
use crate::services::hdr_service;

const BLUR_WGSL: &str = include_str!("../../../shared/shaders/blur_luma.wgsl");
const DEVELOP_WGSL: &str = include_str!("../../../shared/shaders/develop.wgsl");

/// 分块渲染尺寸（2048×2048，单块 MRT 显存开销仅 ~48 MB）。
const EXPORT_TILE_SIZE: u32 = 2048;

struct WgpuExportRuntime {
    device: wgpu::Device,
    queue: wgpu::Queue,
    max_texture_dim: u32,
    blur_bgl: wgpu::BindGroupLayout,
    blur_h_pipeline: wgpu::RenderPipeline,
    blur_v_pipeline: wgpu::RenderPipeline,
    develop_bgl: wgpu::BindGroupLayout,
    export_pipeline: wgpu::RenderPipeline,
    linear_sampler: wgpu::Sampler,
}

static WGPU_RUNTIME: OnceLock<Result<Mutex<WgpuExportRuntime>, String>> = OnceLock::new();

fn get_runtime() -> Result<&'static Mutex<WgpuExportRuntime>, AppError> {
    let res = WGPU_RUNTIME.get_or_init(|| {
        pollster::block_on(WgpuExportRuntime::init()).map(Mutex::new)
    });
    match res {
        Ok(lock) => Ok(lock),
        Err(msg) => Err(AppError::General(format!("初始化 GPU 导出引擎失败: {}", msg))),
    }
}

impl WgpuExportRuntime {
    async fn init() -> Result<Self, String> {
        let instance = wgpu::Instance::default();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("未找到可用 GPU 适配器: {:?}", e))?;

        let limits = adapter.limits();
        let max_texture_dim = limits.max_texture_dimension_2d.min(16384);

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("myphoto-export-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits {
                    max_texture_dimension_2d: max_texture_dim,
                    ..wgpu::Limits::downlevel_defaults()
                },
                ..Default::default()
            })
            .await
            .map_err(|e| format!("创建 wgpu Device 失败: {:?}", e))?;

        let blur_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blur_luma.wgsl"),
            source: wgpu::ShaderSource::Wgsl(BLUR_WGSL.into()),
        });
        let develop_module = {
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let m = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("develop.wgsl"),
                source: wgpu::ShaderSource::Wgsl(DEVELOP_WGSL.into()),
            });
            if let Some(err) = scope.pop().await {
                let info = m.get_compilation_info().await;
                let details: Vec<String> = info
                    .messages
                    .iter()
                    .map(|msg| format!("{:?}: {}", msg.location, msg.message))
                    .collect();
                return Err(format!("develop.wgsl 编译失败: {} | {:?}", err, details));
            }
            m
        };

        let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blur-layout"),
            bind_group_layouts: &[Some(&blur_bgl)],
            immediate_size: 0,
        });

        let blur_h_pipeline = make_single_target_pipeline(
            &device,
            &blur_layout,
            &blur_module,
            "vs_main",
            "fs_luma_h",
            wgpu::TextureFormat::Rgba16Float,
            "blur-h-pipeline",
        );
        let blur_v_pipeline = make_single_target_pipeline(
            &device,
            &blur_layout,
            &blur_module,
            "vs_main",
            "fs_blur_v",
            wgpu::TextureFormat::Rgba16Float,
            "blur-v-pipeline",
        );

        let develop_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("develop-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let develop_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("develop-layout"),
            bind_group_layouts: &[Some(&develop_bgl)],
            immediate_size: 0,
        });

        let export_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("develop-export-pipeline"),
            layout: Some(&develop_layout),
            vertex: wgpu::VertexState {
                module: &develop_module,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &develop_module,
                entry_point: Some("fs_export"),
                compilation_options: Default::default(),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear-clamp-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Ok(Self {
            device,
            queue,
            max_texture_dim,
            blur_bgl,
            blur_h_pipeline,
            blur_v_pipeline,
            develop_bgl,
            export_pipeline,
            linear_sampler,
        })
    }

    /// 渲染全尺寸图像并返回 `(out_width, out_height, hdr_linear_rgb_f32, sdr_rgb8)`。
    fn render_full_image(
        &self,
        full: &FullLinearImage,
        params: &EditParams,
    ) -> Result<(u32, u32, Vec<f32>, Vec<u8>), AppError> {
        // 若超大画幅超过硬件单纹理上限（罕见，例如 > 16384），安全等比降到硬件上限
        let (src_w, src_h, src_rgba16f) = prepare_rgba16f_source(full, self.max_texture_dim)?;
        let geom = edit_math::compute_geometry_layout(src_w, src_h, &params.geometry);
        let out_w = geom.output_width;
        let out_h = geom.output_height;

        // 1. 上传源纹理（Linear Display P3 RGBA16F）
        let src_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("export-src-tex"),
            size: wgpu::Extent3d {
                width: src_w,
                height: src_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.write_texture(
            src_tex.as_image_copy(),
            &src_rgba16f,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(src_w * 8),
                rows_per_image: Some(src_h),
            },
            wgpu::Extent3d {
                width: src_w,
                height: src_h,
                depth_or_array_layers: 1,
            },
        );
        let src_view = src_tex.create_view(&Default::default());

        // 2. 生成 1/8 降采样模糊局部亮度图（全图计算，跨 tile 绝对零接缝！）
        let luma_w = (src_w / 8).clamp(32, 512);
        let luma_h = (src_h / 8).clamp(32, 512);
        let luma_tmp = self.create_rt_texture(luma_w, luma_h, wgpu::TextureFormat::Rgba16Float);
        let luma_final = self.create_rt_texture(luma_w, luma_h, wgpu::TextureFormat::Rgba16Float);
        let luma_tmp_view = luma_tmp.create_view(&Default::default());
        let luma_final_view = luma_final.create_view(&Default::default());

        let film_mode_f = if params.film.mode == FilmMode::NegativeLinear {
            1.0
        } else {
            0.0
        };
        let blur_h_u = BlurUniforms {
            step_and_mode: [1.5 / (luma_w as f32), 0.0, film_mode_f, 0.0],
            film_base: [
                params.film.base_rgb[0],
                params.film.base_rgb[1],
                params.film.base_rgb[2],
                0.0,
            ],
        };
        let blur_v_u = BlurUniforms {
            step_and_mode: [0.0, 1.5 / (luma_h as f32), film_mode_f, 0.0],
            film_base: blur_h_u.film_base,
        };
        let blur_h_buf = self.create_uniform_buf(bytemuck::bytes_of(&blur_h_u));
        let blur_v_buf = self.create_uniform_buf(bytemuck::bytes_of(&blur_v_u));

        let blur_h_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blur-h-bg"),
            layout: &self.blur_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: blur_h_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&src_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.linear_sampler) },
            ],
        });
        let blur_v_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("blur-v-bg"),
            layout: &self.blur_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: blur_v_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&luma_tmp_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.linear_sampler) },
            ],
        });

        {
            let mut enc = self.device.create_command_encoder(&Default::default());
            run_fullscreen_pass(&mut enc, &luma_tmp_view, &self.blur_h_pipeline, &blur_h_bg);
            run_fullscreen_pass(&mut enc, &luma_final_view, &self.blur_v_pipeline, &blur_v_bg);
            self.queue.submit(std::iter::once(enc.finish()));
        }

        // 3. 上传 1024×1 RGBA16F 四通道单调三次曲线 LUT
        let (lut_bytes, curve_slopes) = edit_math::build_curve_lut_rgba16f(&params.curve);
        let lut_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("export-lut-tex"),
            size: wgpu::Extent3d {
                width: CURVE_LUT_SIZE as u32,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.write_texture(
            lut_tex.as_image_copy(),
            &lut_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((CURVE_LUT_SIZE * 8) as u32),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: CURVE_LUT_SIZE as u32,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let lut_view = lut_tex.create_view(&Default::default());

        // 4. 分块 MRT 渲染并回读（每次最多 2048×2048，峰值显存极低）
        let uniform_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export-develop-uniform"),
            size: std::mem::size_of::<DevelopUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let develop_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("export-develop-bg"),
            layout: &self.develop_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&src_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&luma_final_view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&lut_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&self.linear_sampler) },
            ],
        });

        let total_px = (out_w as usize) * (out_h as usize);
        let mut out_hdr_rgb = vec![0.0f32; total_px * 3];
        let mut out_sdr_rgb = vec![0u8; total_px * 3];

        let mut ty = 0u32;
        while ty < out_h {
            let th = (out_h - ty).min(EXPORT_TILE_SIZE);
            let mut tx = 0u32;
            while tx < out_w {
                let tw = (out_w - tx).min(EXPORT_TILE_SIZE);

                // 计算该 tile 对应的裁切子 UV 矩形
                let tile_uv_x = geom.crop_uv[0] + (tx as f32 / out_w as f32) * geom.crop_uv[2];
                let tile_uv_y = geom.crop_uv[1] + (ty as f32 / out_h as f32) * geom.crop_uv[3];
                let tile_uv_w = (tw as f32 / out_w as f32) * geom.crop_uv[2];
                let tile_uv_h = (th as f32 / out_h as f32) * geom.crop_uv[3];

                let uniforms = edit_math::build_develop_uniforms(
                    params,
                    curve_slopes,
                    &geom,
                    full.is_native_hdr,
                    [tile_uv_x, tile_uv_y, tile_uv_w, tile_uv_h],
                    ((tx * 13 + ty * 7) % 1024) as f32 * 0.01,
                );
                self.queue
                    .write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniforms));

                let hdr_rt = self.create_export_rt(tw, th, wgpu::TextureFormat::Rgba16Float);
                let sdr_rt = self.create_export_rt(tw, th, wgpu::TextureFormat::Rgba8Unorm);
                let hdr_view = hdr_rt.create_view(&Default::default());
                let sdr_view = sdr_rt.create_view(&Default::default());

                let hdr_bpr = align_256(tw * 8);
                let sdr_bpr = align_256(tw * 4);
                let hdr_staging = self.create_readback_buf((hdr_bpr as u64) * (th as u64));
                let sdr_staging = self.create_readback_buf((sdr_bpr as u64) * (th as u64));

                let mut enc = self.device.create_command_encoder(&Default::default());
                {
                    let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("export-tile-pass"),
                        color_attachments: &[
                            Some(wgpu::RenderPassColorAttachment {
                                view: &hdr_view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                    store: wgpu::StoreOp::Store,
                                },
                            }),
                            Some(wgpu::RenderPassColorAttachment {
                                view: &sdr_view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                    store: wgpu::StoreOp::Store,
                                },
                            }),
                        ],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    rpass.set_pipeline(&self.export_pipeline);
                    rpass.set_bind_group(0, &develop_bg, &[]);
                    rpass.draw(0..3, 0..1);
                }

                enc.copy_texture_to_buffer(
                    hdr_rt.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &hdr_staging,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(hdr_bpr),
                            rows_per_image: Some(th),
                        },
                    },
                    wgpu::Extent3d {
                        width: tw,
                        height: th,
                        depth_or_array_layers: 1,
                    },
                );
                enc.copy_texture_to_buffer(
                    sdr_rt.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &sdr_staging,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(sdr_bpr),
                            rows_per_image: Some(th),
                        },
                    },
                    wgpu::Extent3d {
                        width: tw,
                        height: th,
                        depth_or_array_layers: 1,
                    },
                );

                self.queue.submit(std::iter::once(enc.finish()));

                let hdr_bytes = map_and_read_buffer(&self.device, &hdr_staging)?;
                let sdr_bytes = map_and_read_buffer(&self.device, &sdr_staging)?;

                // 拷贝该 tile 像素到全尺寸输出缓冲区
                for row in 0..th {
                    let dst_y = (ty + row) as usize;
                    let hdr_row = &hdr_bytes[(row as usize) * (hdr_bpr as usize)..];
                    let sdr_row = &sdr_bytes[(row as usize) * (sdr_bpr as usize)..];

                    for col in 0..tw {
                        let dst_idx = (dst_y * (out_w as usize) + (tx + col) as usize) * 3;
                        let h_off = (col as usize) * 8;
                        out_hdr_rgb[dst_idx] =
                            f16::from_le_bytes([hdr_row[h_off], hdr_row[h_off + 1]]).to_f32();
                        out_hdr_rgb[dst_idx + 1] =
                            f16::from_le_bytes([hdr_row[h_off + 2], hdr_row[h_off + 3]]).to_f32();
                        out_hdr_rgb[dst_idx + 2] =
                            f16::from_le_bytes([hdr_row[h_off + 4], hdr_row[h_off + 5]]).to_f32();

                        let s_off = (col as usize) * 4;
                        out_sdr_rgb[dst_idx] = sdr_row[s_off];
                        out_sdr_rgb[dst_idx + 1] = sdr_row[s_off + 1];
                        out_sdr_rgb[dst_idx + 2] = sdr_row[s_off + 2];
                    }
                }

                tx += EXPORT_TILE_SIZE;
            }
            ty += EXPORT_TILE_SIZE;
        }

        Ok((out_w, out_h, out_hdr_rgb, out_sdr_rgb))
    }

    fn create_rt_texture(&self, w: u32, h: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rt-tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    fn create_export_rt(&self, w: u32, h: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("export-tile-rt"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    fn create_uniform_buf(&self, bytes: &[u8]) -> wgpu::Buffer {
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("uniform-buf"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&buf, 0, bytes);
        buf
    }

    fn create_readback_buf(&self, size: u64) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback-buf"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        })
    }
}

fn make_single_target_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    vs_entry: &str,
    fs_entry: &str,
    format: wgpu::TextureFormat,
    label: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vs_entry),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fs_entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn run_fullscreen_pass(
    encoder: &mut wgpu::CommandEncoder,
    target_view: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
) {
    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("fullscreen-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    rpass.set_pipeline(pipeline);
    rpass.set_bind_group(0, bind_group, &[]);
    rpass.draw(0..3, 0..1);
}

fn align_256(bytes: u32) -> u32 {
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    bytes.div_ceil(align) * align
}

fn map_and_read_buffer(device: &wgpu::Device, buf: &wgpu::Buffer) -> Result<Vec<u8>, AppError> {
    let slice = buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map_err(|e| AppError::General(format!("wgpu poll 失败: {:?}", e)))?;
    rx.recv()
        .map_err(|_| AppError::General("wgpu map_async 通道断开".to_string()))?
        .map_err(|e| AppError::General(format!("wgpu 缓冲区回读失败: {:?}", e)))?;

    let data = slice
        .get_mapped_range()
        .map_err(|e| AppError::General(format!("读取 wgpu 映射区间失败: {:?}", e)))?
        .to_vec();
    buf.unmap();
    Ok(data)
}

fn prepare_rgba16f_source(
    full: &FullLinearImage,
    max_dim: u32,
) -> Result<(u32, u32, Vec<u8>), AppError> {
    let (src_w, src_h, resized_opt) = if full.width.max(full.height) <= max_dim {
        (full.width, full.height, None)
    } else {
        use fast_image_resize::images::{Image as FirImage, ImageRef as FirImageRef};
        use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
        let scale = max_dim as f64 / full.width.max(full.height) as f64;
        let dw = ((full.width as f64 * scale).round() as u32).max(1);
        let dh = ((full.height as f64 * scale).round() as u32).max(1);
        let src_bytes: &[u8] = bytemuck::cast_slice(&full.linear_p3_rgb);
        let src_view = FirImageRef::new(full.width, full.height, src_bytes, PixelType::F32x3)
            .map_err(|e| AppError::General(format!("构造导出缩放源失败: {}", e)))?;
        let mut dst_view = FirImage::new(dw, dh, PixelType::F32x3);
        let mut resizer = Resizer::new();
        let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
        resizer
            .resize(&src_view, &mut dst_view, &opts)
            .map_err(|e| AppError::General(format!("导出源缩放失败: {}", e)))?;
        let floats = bytemuck::cast_slice::<u8, f32>(&dst_view.into_vec()).to_vec();
        (dw, dh, Some(floats))
    };

    let rgb = resized_opt.as_deref().unwrap_or(&full.linear_p3_rgb);
    let px_count = (src_w as usize) * (src_h as usize);
    let mut out = vec![0u8; px_count * 8];
    let one = f16::from_f32(1.0).to_bits().to_le_bytes();
    out.par_chunks_exact_mut(8)
        .zip(rgb.par_chunks_exact(3))
        .for_each(|(dst, src)| {
            dst[0..2].copy_from_slice(&f16::from_f32(src[0].clamp(-2.0, 64.0)).to_bits().to_le_bytes());
            dst[2..4].copy_from_slice(&f16::from_f32(src[1].clamp(-2.0, 64.0)).to_bits().to_le_bytes());
            dst[4..6].copy_from_slice(&f16::from_f32(src[2].clamp(-2.0, 64.0)).to_bits().to_le_bytes());
            dst[6..8].copy_from_slice(&one);
        });
    Ok((src_w, src_h, out))
}

/// 推导出默认不覆盖原图的导出文件路径（例如 `001.tif` → `001_edited.jpg` / `001_edited.tif`）。
pub fn default_export_path(source: &Path, format: ExportFormat) -> PathBuf {
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("photo");
    let ext = match format {
        ExportFormat::UltraHdrJpg | ExportFormat::Jpg => "jpg",
        ExportFormat::Tiff16 => "tif",
    };
    let candidate = source.with_file_name(format!("{}_edited.{}", stem, ext));
    if candidate != source {
        return candidate;
    }
    source.with_file_name(format!("{}_export.{}", stem, ext))
}

/// 写出无损 16-bit RGB TIFF（编码到 Display P3，附带 Display P3 ICC Profile，不做抖动）。
fn write_16bit_tiff(
    hdr_linear_rgb: &[f32],
    width: u32,
    height: u32,
    output_path: &Path,
) -> Result<(), AppError> {
    let rgb16: Vec<u16> = hdr_linear_rgb
        .par_iter()
        .map(|&v| {
            let enc = srgb_oetf(v.clamp(0.0, 1.0));
            (enc * 65535.0).round().clamp(0.0, 65535.0) as u16
        })
        .collect();

    let tmp = output_path.with_extension(format!("myphoto-tif-{}.tmp", std::process::id()));
    {
        let file = File::create(&tmp)?;
        let mut encoder = tiff::encoder::TiffEncoder::new(BufWriter::new(file))
            .map_err(|e| AppError::General(format!("创建 16-bit TIFF 编码器失败: {}", e)))?;
        let mut img = encoder
            .new_image::<tiff::encoder::colortype::RGB16>(width, height)
            .map_err(|e| AppError::General(format!("初始化 16-bit TIFF 图像失败: {}", e)))?;
        let icc = hdr_service::display_p3_icc_profile();
        let _ = img.encoder().write_tag(tiff::tags::Tag::IccProfile, icc);
        img.write_data(&rgb16)
            .map_err(|e| AppError::General(format!("写入 16-bit TIFF 像素失败: {}", e)))?;
    }
    if let Err(err) = std::fs::rename(&tmp, output_path) {
        let _ = std::fs::remove_file(output_path);
        if let Err(err2) = std::fs::rename(&tmp, output_path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(AppError::General(format!(
                "保存 16-bit TIFF 失败: {} / {}",
                err, err2
            )));
        }
    }
    Ok(())
}

/// 执行单张全尺寸非破坏编辑导出（永不覆写源母版文件）。
pub fn export_single_image(request: &ExportRequest) -> Result<ExportResult, AppError> {
    let source = Path::new(&request.source_path);
    if !source.is_file() {
        return Err(AppError::General(format!("源文件不存在: {}", request.source_path)));
    }

    let output_path = match request.output_path.as_deref() {
        Some(raw) if !raw.trim().is_empty() => PathBuf::from(raw),
        _ => default_export_path(source, request.format),
    };

    // 硬性保护：永不覆盖当前正在编辑的原母版文件
    if same_path_insensitive(source, &output_path) {
        return Err(AppError::General("导出路径不能覆盖原图文件，请选择其他文件名".to_string()));
    }
    if let Some(parent) = output_path.parent() {
        if !parent.exists() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let full = edit_source_service::decode_full_linear_p3(source)?;
    let quality = request.quality.unwrap_or(94).clamp(50, 100);

    // 导出 Ultra HDR JPG 时，如果用户显式选了 UltraHdrJpg 格式，确保 hdr 扩展处于激活状态
    let mut effective_params = request.params.clone();
    if request.format == ExportFormat::UltraHdrJpg && !effective_params.hdr.enabled {
        effective_params.hdr.enabled = true;
    }

    let runtime_lock = get_runtime()?;
    let (out_w, out_h, hdr_rgb, sdr_rgb) = {
        let runtime = runtime_lock.lock().unwrap_or_else(|e| e.into_inner());
        runtime.render_full_image(&full, &effective_params)?
    };

    match request.format {
        ExportFormat::UltraHdrJpg => {
            hdr_service::write_edited_ultra_hdr_jpeg(
                &sdr_rgb,
                &hdr_rgb,
                out_w,
                out_h,
                quality,
                source,
                &output_path,
            )?;
        }
        ExportFormat::Jpg => {
            hdr_service::write_edited_standard_jpeg(
                &sdr_rgb,
                out_w,
                out_h,
                quality,
                source,
                &output_path,
            )?;
        }
        ExportFormat::Tiff16 => {
            write_16bit_tiff(&hdr_rgb, out_w, out_h, &output_path)?;
        }
    }

    Ok(ExportResult {
        source_path: request.source_path.clone(),
        output_path: Some(output_path.to_string_lossy().to_string()),
        width: out_w,
        height: out_h,
        success: true,
        error: None,
    })
}

fn same_path_insensitive(a: &Path, b: &Path) -> bool {
    let ca = std::fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = std::fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    #[cfg(windows)]
    {
        ca.to_string_lossy().eq_ignore_ascii_case(&cb.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        ca == cb
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgb, RgbImage};

    #[test]
    fn test_wgpu_export_identity_and_ultra_hdr() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_output")
            .join(format!("wgpu_export_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src = dir.join("film_frame.tif");
        let mut img = RgbImage::new(64, 48);
        for (x, y, px) in img.enumerate_pixels_mut() {
            if x < 8 && y < 8 {
                // 左上角放一个纯亮红标记块，用于验证旋转 90° 后准确落到右上角
                *px = Rgb([240, 20, 20]);
            } else {
                *px = Rgb([
                    ((x * 4).min(255)) as u8,
                    ((y * 5).min(255)) as u8,
                    (((x + y) * 2).min(255)) as u8,
                ]);
            }
        }
        img.save_with_format(&src, ImageFormat::Tiff).unwrap();

        // 1. 测试标准 JPG 导出
        let jpg_out = dir.join("film_frame_edited.jpg");
        let req_jpg = ExportRequest {
            source_path: src.to_string_lossy().to_string(),
            output_path: Some(jpg_out.to_string_lossy().to_string()),
            format: ExportFormat::Jpg,
            quality: Some(95),
            params: EditParams::default(),
        };
        let res_jpg = export_single_image(&req_jpg).expect("wgpu JPG export should succeed");
        assert!(res_jpg.success);
        assert_eq!((res_jpg.width, res_jpg.height), (64, 48));
        assert!(jpg_out.exists());

        // 2. 测试 Ultra HDR JPG 导出 + 裁剪旋转
        let hdr_out = dir.join("film_frame_hdr.jpg");
        let mut params = EditParams::default();
        params.hdr.enabled = true;
        params.hdr.strength = 1.2;
        params.tone.exposure = 0.3;
        params.geometry.rotate90 = 1;
        let req_hdr = ExportRequest {
            source_path: src.to_string_lossy().to_string(),
            output_path: Some(hdr_out.to_string_lossy().to_string()),
            format: ExportFormat::UltraHdrJpg,
            quality: Some(92),
            params,
        };
        let res_hdr = export_single_image(&req_hdr).expect("wgpu Ultra HDR export should succeed");
        assert_eq!((res_hdr.width, res_hdr.height), (48, 64));
        let hdr_bytes = std::fs::read(&hdr_out).unwrap();
        let unpacked = hdr_service::unpack_ultra_hdr_jpeg(&hdr_bytes)
            .expect("exported Ultra HDR JPEG should unpack cleanly");
        assert_eq!((unpacked.width, unpacked.height), (48, 64));
        // 顺时针旋转 90° 后，原左上角红色标记块必须精确落到目标图右上角 (44, 3)
        let idx = (3 * 48 + 44) * 3;
        assert!(
            unpacked.base_rgb8[idx] > 200 && unpacked.base_rgb8[idx + 1] < 80,
            "rotated red corner marker should land at top-right, got {:?}",
            &unpacked.base_rgb8[idx..idx + 3]
        );

        // 3. 测试 16-bit TIFF 导出
        let tif_out = dir.join("film_frame_16bit.tif");
        let req_tif = ExportRequest {
            source_path: src.to_string_lossy().to_string(),
            output_path: Some(tif_out.to_string_lossy().to_string()),
            format: ExportFormat::Tiff16,
            quality: None,
            params: EditParams::default(),
        };
        let res_tif = export_single_image(&req_tif).expect("wgpu 16-bit TIFF export should succeed");
        assert_eq!((res_tif.width, res_tif.height), (64, 48));
        let decoded_tif = crate::services::raw_decoders::fff_decoder::decode_tiff_or_fff_high_precision(&tif_out)
            .expect("exported 16-bit TIFF should decode");
        assert!(decoded_tif.is_16bit);
        assert!(decoded_tif.icc_profile.is_some());

        // 4. 顺带验证 histogram.wgsl 与 sourceIngest.wgsl 在真实 wgpu 设备上也能零错误编译
        let hist_wgsl = include_str!("../../../shared/shaders/histogram.wgsl");
        let ingest_wgsl = include_str!("../../../src/editor/sourceIngest.wgsl");
        let rt_lock = get_runtime().unwrap();
        let rt = rt_lock.lock().unwrap();
        for (label, code) in [
            ("histogram.wgsl", hist_wgsl),
            ("sourceIngest.wgsl", ingest_wgsl),
        ] {
            let scope = rt.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let _mod = rt.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(code.into()),
            });
            let err = pollster::block_on(scope.pop());
            assert!(err.is_none(), "{} WGSL 编译校验失败: {:?}", label, err);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
