// WebGPU 统一 HDR 实时渲染引擎 + GPU Ingest/Mipmap 金字塔 + Compute Shader SDR/HDR 双区直方图。
// 物理共享 `shared/shaders/blur_luma.wgsl`、`develop.wgsl`、`histogram.wgsl`。

import blurLumaWgsl from '../../shared/shaders/blur_luma.wgsl?raw'
import developWgsl from '../../shared/shaders/develop.wgsl?raw'
import histogramWgsl from '../../shared/shaders/histogram.wgsl?raw'
import sourceIngestWgsl from './sourceIngest.wgsl?raw'

import {
  buildCurveLutRgba16f,
  computeGeometryLayout,
  CURVE_LUT_SIZE,
  DEVELOP_UNIFORM_FLOATS,
  packDevelopUniforms,
  type GeometryLayout,
} from './math'
import type { ParsedEditSourcePacket } from './sourcePacket'
import type { DualZoneHistogram, EditParams } from './types'

const HIST_BINS_PER_CHANNEL = 384
const HIST_TOTAL_U32 = HIST_BINS_PER_CHANNEL * 4
const HIST_BYTE_SIZE = HIST_TOTAL_U32 * 4
const HIST_WORK_MAX_DIM = 384
const MAX_MIP_SLOTS = 16
const MIP_UNIFORM_STRIDE = 256

export interface WebGpuCapabilities {
  hdrCanvasActive: boolean
  displayIsHdr: boolean
  canvasFormat: GPUTextureFormat
  colorSpace: PredefinedColorSpace
  maxTextureDimension2D: number
}

export interface PreviewRenderState {
  params: EditParams
  scale: number
  tx: number
  ty: number
  cssWidth: number
  cssHeight: number
  bypassEdits: boolean
  showClipping: boolean
  cropOverlayMode: boolean
}

export class WebGpuEditRenderer {
  private canvas: HTMLCanvasElement
  private context: GPUCanvasContext | null = null
  private device: GPUDevice | null = null
  private maxTextureDim = 8192
  private capabilities: WebGpuCapabilities = {
    hdrCanvasActive: false,
    displayIsHdr: false,
    canvasFormat: 'rgba16float',
    colorSpace: 'display-p3',
    maxTextureDimension2D: 8192,
  }

  private linearSampler: GPUSampler | null = null
  private anisoSampler: GPUSampler | null = null

  // GPU Ingest（RGBA8 / RGBA16U → Linear P3 Mip 0）+ Mitchell Mipmap 金字塔管线
  private ingestU8Bgl: GPUBindGroupLayout | null = null
  private ingestU8Pipeline: GPURenderPipeline | null = null
  private ingestU16Bgl: GPUBindGroupLayout | null = null
  private ingestU16Pipeline: GPURenderPipeline | null = null
  private mipBgl: GPUBindGroupLayout | null = null
  private mipPipeline: GPURenderPipeline | null = null
  private ingestUniformBuf: GPUBuffer | null = null
  private mipUniformBuf: GPUBuffer | null = null

  private blurBgl: GPUBindGroupLayout | null = null
  private blurHPipeline: GPURenderPipeline | null = null
  private blurVPipeline: GPURenderPipeline | null = null
  private developBgl: GPUBindGroupLayout | null = null
  private previewPipeline: GPURenderPipeline | null = null
  private workLinearPipeline: GPURenderPipeline | null = null
  private histBgl: GPUBindGroupLayout | null = null
  private histPipeline: GPUComputePipeline | null = null

  private developUniformBuf: GPUBuffer | null = null
  private workUniformBuf: GPUBuffer | null = null
  private blurHUniformBuf: GPUBuffer | null = null
  private blurVUniformBuf: GPUBuffer | null = null
  private lutTex: GPUTexture | null = null

  private srcTex: GPUTexture | null = null
  private lumaTmpTex: GPUTexture | null = null
  private lumaFinalTex: GPUTexture | null = null
  private workTex: GPUTexture | null = null
  private workW = 1
  private workH = 1

  private histStorageBuf: GPUBuffer | null = null
  private histStagingBuf: GPUBuffer | null = null
  private histZeroData = new Uint32Array(HIST_TOTAL_U32)
  private histReadInFlight = false
  private histPendingRequest = false
  private histLastRunAt = 0
  private histTimer: number | null = null
  private onHistogramCb: ((hist: DualZoneHistogram) => void) | null = null

  private developBgPreview: GPUBindGroup | null = null
  private developBgWork: GPUBindGroup | null = null
  private histBg: GPUBindGroup | null = null

  private currentMeta: ParsedEditSourcePacket['meta'] | null = null
  private lastCurveSignature = ''
  private lastCurveSlopes: [number, number, number, number] = [1, 1, 1, 1]
  private lastBlurSignature = ''
  private uniformScratch = new Float32Array(DEVELOP_UNIFORM_FLOATS)
  private workUniformScratch = new Float32Array(DEVELOP_UNIFORM_FLOATS)
  private lastState: PreviewRenderState | null = null
  private disposed = false

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas
  }

  getCaps(): WebGpuCapabilities {
    return this.capabilities
  }

  getMaxTextureDim(): number {
    return this.maxTextureDim
  }

  setHistogramCallback(cb: ((hist: DualZoneHistogram) => void) | null): void {
    this.onHistogramCb = cb
  }

  async init(): Promise<WebGpuCapabilities> {
    if (typeof navigator === 'undefined' || !navigator.gpu) {
      throw new Error(
        '当前 WebView 不支持 WebGPU（请使用 Windows WebView2 或升级至最新 macOS 26+）',
      )
    }

    const adapter =
      (await navigator.gpu.requestAdapter({ powerPreference: 'high-performance' })) ??
      (await navigator.gpu.requestAdapter())
    if (!adapter) {
      throw new Error('未找到可用的 WebGPU 图形适配器，请检查显卡驱动')
    }

    // 申请显卡支持的真实最大纹理边长（上限 16384），让高像素胶片扫描 1:1 直上显存
    const adapterMaxDim = adapter.limits?.maxTextureDimension2D ?? 8192
    const targetMaxDim = Math.min(Math.max(adapterMaxDim, 8192), 16384)
    let device: GPUDevice
    try {
      device = await adapter.requestDevice({
        requiredLimits: {
          maxTextureDimension2D: targetMaxDim,
        },
      })
    } catch {
      device = await adapter.requestDevice()
    }
    if (this.disposed) {
      device.destroy()
      return this.capabilities
    }
    this.device = device
    this.maxTextureDim = device.limits?.maxTextureDimension2D ?? 8192

    const context = this.canvas.getContext('webgpu')
    if (!context) {
      throw new Error('无法创建 WebGPU 画布上下文')
    }
    this.context = context

    const displayIsHdr = window.matchMedia?.('(dynamic-range: high)').matches ?? false
    let hdrCanvasActive = false
    let canvasFormat: GPUTextureFormat = 'rgba16float'
    let colorSpace: PredefinedColorSpace = 'display-p3'

    try {
      context.configure({
        device,
        format: 'rgba16float',
        colorSpace: 'display-p3',
        toneMapping: { mode: 'extended' },
        alphaMode: 'premultiplied',
      })
      const cfg = context.getConfiguration?.()
      hdrCanvasActive = cfg ? cfg.toneMapping?.mode === 'extended' : true
    } catch {
      // 降级到首选 SDR Display P3 格式
      canvasFormat = navigator.gpu.getPreferredCanvasFormat()
      try {
        context.configure({
          device,
          format: canvasFormat,
          colorSpace: 'display-p3',
          alphaMode: 'premultiplied',
        })
      } catch {
        colorSpace = 'srgb'
        context.configure({
          device,
          format: canvasFormat,
          colorSpace: 'srgb',
          alphaMode: 'premultiplied',
        })
      }
      hdrCanvasActive = false
    }

    this.capabilities = {
      hdrCanvasActive,
      displayIsHdr,
      canvasFormat,
      colorSpace,
      maxTextureDimension2D: this.maxTextureDim,
    }

    this.createPipelines(device, canvasFormat)
    return this.capabilities
  }

  private createPipelines(device: GPUDevice, canvasFormat: GPUTextureFormat): void {
    const ingestModule = device.createShaderModule({ label: 'source_ingest', code: sourceIngestWgsl })
    const blurModule = device.createShaderModule({ label: 'blur_luma', code: blurLumaWgsl })
    const developModule = device.createShaderModule({ label: 'develop', code: developWgsl })
    const histModule = device.createShaderModule({ label: 'histogram', code: histogramWgsl })

    this.linearSampler = device.createSampler({
      magFilter: 'linear',
      minFilter: 'linear',
      addressModeU: 'clamp-to-edge',
      addressModeV: 'clamp-to-edge',
    })

    // 主画布三线性 + 4x 各向异性采样器（配合 GPU Mipmap 金字塔，Fit 视图锐利无摩尔纹）
    this.anisoSampler = device.createSampler({
      magFilter: 'linear',
      minFilter: 'linear',
      mipmapFilter: 'linear',
      maxAnisotropy: 4,
      addressModeU: 'clamp-to-edge',
      addressModeV: 'clamp-to-edge',
    })

    // 0. GPU 源图 Ingest（RGBA8 / RGBA16U → Linear P3）+ Mitchell Mipmap 金字塔管线
    this.ingestU8Bgl = device.createBindGroupLayout({
      entries: [
        { binding: 0, visibility: GPUShaderStage.FRAGMENT, buffer: { type: 'uniform' } },
        { binding: 1, visibility: GPUShaderStage.FRAGMENT, texture: { sampleType: 'float' } },
      ],
    })
    this.ingestU8Pipeline = device.createRenderPipeline({
      layout: device.createPipelineLayout({ bindGroupLayouts: [this.ingestU8Bgl] }),
      vertex: { module: ingestModule, entryPoint: 'vs_fullscreen' },
      fragment: {
        module: ingestModule,
        entryPoint: 'fs_ingest_u8',
        targets: [{ format: 'rgba16float' }],
      },
    })

    this.ingestU16Bgl = device.createBindGroupLayout({
      entries: [
        { binding: 0, visibility: GPUShaderStage.FRAGMENT, buffer: { type: 'uniform' } },
        { binding: 2, visibility: GPUShaderStage.FRAGMENT, texture: { sampleType: 'uint' } },
      ],
    })
    this.ingestU16Pipeline = device.createRenderPipeline({
      layout: device.createPipelineLayout({ bindGroupLayouts: [this.ingestU16Bgl] }),
      vertex: { module: ingestModule, entryPoint: 'vs_fullscreen' },
      fragment: {
        module: ingestModule,
        entryPoint: 'fs_ingest_u16',
        targets: [{ format: 'rgba16float' }],
      },
    })

    this.mipBgl = device.createBindGroupLayout({
      entries: [
        { binding: 3, visibility: GPUShaderStage.FRAGMENT, buffer: { type: 'uniform' } },
        { binding: 4, visibility: GPUShaderStage.FRAGMENT, texture: { sampleType: 'float' } },
      ],
    })
    this.mipPipeline = device.createRenderPipeline({
      layout: device.createPipelineLayout({ bindGroupLayouts: [this.mipBgl] }),
      vertex: { module: ingestModule, entryPoint: 'vs_fullscreen' },
      fragment: {
        module: ingestModule,
        entryPoint: 'fs_downsample_mip',
        targets: [{ format: 'rgba16float' }],
      },
    })

    // 1. 1/8 局部亮度高斯模糊管线
    this.blurBgl = device.createBindGroupLayout({
      entries: [
        { binding: 0, visibility: GPUShaderStage.FRAGMENT, buffer: { type: 'uniform' } },
        { binding: 1, visibility: GPUShaderStage.FRAGMENT, texture: { sampleType: 'float' } },
        { binding: 2, visibility: GPUShaderStage.FRAGMENT, sampler: { type: 'filtering' } },
      ],
    })
    const blurLayout = device.createPipelineLayout({ bindGroupLayouts: [this.blurBgl] })
    this.blurHPipeline = device.createRenderPipeline({
      layout: blurLayout,
      vertex: { module: blurModule, entryPoint: 'vs_main' },
      fragment: {
        module: blurModule,
        entryPoint: 'fs_luma_h',
        targets: [{ format: 'rgba16float' }],
      },
    })
    this.blurVPipeline = device.createRenderPipeline({
      layout: blurLayout,
      vertex: { module: blurModule, entryPoint: 'vs_main' },
      fragment: {
        module: blurModule,
        entryPoint: 'fs_blur_v',
        targets: [{ format: 'rgba16float' }],
      },
    })

    // 2. 主调色渲染管线（预览 + 直方图线性工作帧）
    this.developBgl = device.createBindGroupLayout({
      entries: [
        {
          binding: 0,
          visibility: GPUShaderStage.VERTEX | GPUShaderStage.FRAGMENT,
          buffer: { type: 'uniform' },
        },
        { binding: 1, visibility: GPUShaderStage.FRAGMENT, texture: { sampleType: 'float' } },
        { binding: 2, visibility: GPUShaderStage.FRAGMENT, texture: { sampleType: 'float' } },
        { binding: 3, visibility: GPUShaderStage.FRAGMENT, texture: { sampleType: 'float' } },
        { binding: 4, visibility: GPUShaderStage.FRAGMENT, sampler: { type: 'filtering' } },
      ],
    })
    const developLayout = device.createPipelineLayout({ bindGroupLayouts: [this.developBgl] })
    this.previewPipeline = device.createRenderPipeline({
      layout: developLayout,
      vertex: { module: developModule, entryPoint: 'vs_preview' },
      fragment: {
        module: developModule,
        entryPoint: 'fs_preview',
        targets: [
          {
            format: canvasFormat,
            blend: {
              color: { srcFactor: 'src-alpha', dstFactor: 'one-minus-src-alpha' },
              alpha: { srcFactor: 'one', dstFactor: 'one-minus-src-alpha' },
            },
          },
        ],
      },
    })
    this.workLinearPipeline = device.createRenderPipeline({
      layout: developLayout,
      vertex: { module: developModule, entryPoint: 'vs_fullscreen' },
      fragment: {
        module: developModule,
        entryPoint: 'fs_work_linear',
        targets: [{ format: 'rgba16float' }],
      },
    })

    // 3. SDR + HDR 双区直方图 Compute 管线
    this.histBgl = device.createBindGroupLayout({
      entries: [
        {
          binding: 0,
          visibility: GPUShaderStage.COMPUTE,
          texture: { sampleType: 'unfilterable-float' },
        },
        { binding: 1, visibility: GPUShaderStage.COMPUTE, buffer: { type: 'storage' } },
      ],
    })
    this.histPipeline = device.createComputePipeline({
      layout: device.createPipelineLayout({ bindGroupLayouts: [this.histBgl] }),
      compute: { module: histModule, entryPoint: 'cs_main' },
    })

    // 4. 常驻 Uniform / LUT / Histogram 缓冲区
    const uSize = DEVELOP_UNIFORM_FLOATS * 4
    this.ingestUniformBuf = device.createBuffer({
      size: 16,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    })
    this.mipUniformBuf = device.createBuffer({
      size: MAX_MIP_SLOTS * MIP_UNIFORM_STRIDE,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    })
    this.developUniformBuf = device.createBuffer({
      size: uSize,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    })
    this.workUniformBuf = device.createBuffer({
      size: uSize,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    })
    this.blurHUniformBuf = device.createBuffer({
      size: 32,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    })
    this.blurVUniformBuf = device.createBuffer({
      size: 32,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    })

    this.lutTex = device.createTexture({
      size: [CURVE_LUT_SIZE, 1, 1],
      format: 'rgba16float',
      usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST,
    })

    this.histStorageBuf = device.createBuffer({
      size: HIST_BYTE_SIZE,
      usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST | GPUBufferUsage.COPY_SRC,
    })
    this.histStagingBuf = device.createBuffer({
      size: HIST_BYTE_SIZE,
      usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
    })
  }

  /// 上传 `MPES v2` 源图至 GPU：
  /// - 8-bit (`RGBA8`) / 16-bit (`RGBA16U`) 经 <1ms GPU Ingest Pass 线性化为 Linear Display P3 Mip 0；
  /// - Ultra HDR (`RGBA16F`) 直写 Mip 0；
  /// - 紧接着在 GPU 上生成完整 4×4 Mitchell-Netravali 线性光 Mipmap 金字塔。
  uploadSource(packet: ParsedEditSourcePacket): void {
    const device = this.device
    if (
      !device ||
      !this.developBgl ||
      !this.histBgl ||
      !this.lutTex ||
      !this.anisoSampler ||
      !this.ingestU8Bgl ||
      !this.ingestU8Pipeline ||
      !this.ingestU16Bgl ||
      !this.ingestU16Pipeline ||
      !this.mipBgl ||
      !this.mipPipeline ||
      !this.ingestUniformBuf ||
      !this.mipUniformBuf
    ) {
      return
    }

    this.srcTex?.destroy()
    this.lumaTmpTex?.destroy()
    this.lumaFinalTex?.destroy()
    this.workTex?.destroy()

    const { width, height, pixelFormat } = packet.meta
    this.currentMeta = packet.meta
    this.lastBlurSignature = ''

    const mipLevelCount = Math.min(
      Math.floor(Math.log2(Math.max(width, height, 1))) + 1,
      MAX_MIP_SLOTS + 1,
    )

    this.srcTex = device.createTexture({
      size: [width, height, 1],
      mipLevelCount,
      format: 'rgba16float',
      usage:
        GPUTextureUsage.TEXTURE_BINDING |
        GPUTextureUsage.COPY_DST |
        GPUTextureUsage.RENDER_ATTACHMENT,
    })

    let tempUploadTex: GPUTexture | null = null
    const encoder = device.createCommandEncoder()

    if (pixelFormat === 'rgba16f_linear_p3') {
      device.queue.writeTexture(
        { texture: this.srcTex, mipLevel: 0 },
        packet.pixelBytes,
        { bytesPerRow: width * 8, rowsPerImage: height },
        [width, height, 1],
      )
    } else if (pixelFormat === 'rgba8_srgb' || pixelFormat === 'rgba8_display_p3') {
      tempUploadTex = device.createTexture({
        size: [width, height, 1],
        format: 'rgba8unorm',
        usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST,
      })
      device.queue.writeTexture(
        { texture: tempUploadTex },
        packet.pixelBytes,
        { bytesPerRow: width * 4, rowsPerImage: height },
        [width, height, 1],
      )
      const uData = new Uint32Array([pixelFormat === 'rgba8_srgb' ? 1 : 0, 0, 0, 0])
      device.queue.writeBuffer(this.ingestUniformBuf, 0, uData.buffer)

      const bg = device.createBindGroup({
        layout: this.ingestU8Bgl,
        entries: [
          { binding: 0, resource: { buffer: this.ingestUniformBuf } },
          { binding: 1, resource: tempUploadTex.createView() },
        ],
      })
      const pass = encoder.beginRenderPass({
        colorAttachments: [
          {
            view: this.srcTex.createView({ baseMipLevel: 0, mipLevelCount: 1 }),
            loadOp: 'clear',
            storeOp: 'store',
            clearValue: { r: 0, g: 0, b: 0, a: 1 },
          },
        ],
      })
      pass.setPipeline(this.ingestU8Pipeline)
      pass.setBindGroup(0, bg)
      pass.draw(3, 1, 0, 0)
      pass.end()
    } else {
      // rgba16u_srgb / rgba16u_display_p3
      tempUploadTex = device.createTexture({
        size: [width, height, 1],
        format: 'rgba16uint',
        usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST,
      })
      device.queue.writeTexture(
        { texture: tempUploadTex },
        packet.pixelBytes,
        { bytesPerRow: width * 8, rowsPerImage: height },
        [width, height, 1],
      )
      const uData = new Uint32Array([pixelFormat === 'rgba16u_srgb' ? 1 : 0, 0, 0, 0])
      device.queue.writeBuffer(this.ingestUniformBuf, 0, uData.buffer)

      const bg = device.createBindGroup({
        layout: this.ingestU16Bgl,
        entries: [
          { binding: 0, resource: { buffer: this.ingestUniformBuf } },
          { binding: 2, resource: tempUploadTex.createView() },
        ],
      })
      const pass = encoder.beginRenderPass({
        colorAttachments: [
          {
            view: this.srcTex.createView({ baseMipLevel: 0, mipLevelCount: 1 }),
            loadOp: 'clear',
            storeOp: 'store',
            clearValue: { r: 0, g: 0, b: 0, a: 1 },
          },
        ],
      })
      pass.setPipeline(this.ingestU16Pipeline)
      pass.setBindGroup(0, bg)
      pass.draw(3, 1, 0, 0)
      pass.end()
    }

    // 在 GPU 上逐级生成完整线性光 Mitchell-Netravali Mipmap 金字塔（1..mipLevelCount-1）
    if (mipLevelCount > 1) {
      const slotCount = Math.min(mipLevelCount - 1, MAX_MIP_SLOTS)
      const mipStaging = new Uint32Array((slotCount * MIP_UNIFORM_STRIDE) / 4)
      let prevW = width
      let prevH = height
      for (let level = 1; level <= slotCount; level++) {
        const dstW = Math.max(1, prevW >> 1)
        const dstH = Math.max(1, prevH >> 1)
        const base = ((level - 1) * MIP_UNIFORM_STRIDE) / 4
        mipStaging[base] = prevW
        mipStaging[base + 1] = prevH
        mipStaging[base + 2] = dstW
        mipStaging[base + 3] = dstH
        prevW = dstW
        prevH = dstH
      }
      device.queue.writeBuffer(this.mipUniformBuf, 0, mipStaging.buffer)

      for (let level = 1; level <= slotCount; level++) {
        const bg = device.createBindGroup({
          layout: this.mipBgl,
          entries: [
            {
              binding: 3,
              resource: {
                buffer: this.mipUniformBuf,
                offset: (level - 1) * MIP_UNIFORM_STRIDE,
                size: 16,
              },
            },
            {
              binding: 4,
              resource: this.srcTex.createView({ baseMipLevel: level - 1, mipLevelCount: 1 }),
            },
          ],
        })
        const pass = encoder.beginRenderPass({
          colorAttachments: [
            {
              view: this.srcTex.createView({ baseMipLevel: level, mipLevelCount: 1 }),
              loadOp: 'clear',
              storeOp: 'store',
              clearValue: { r: 0, g: 0, b: 0, a: 1 },
            },
          ],
        })
        pass.setPipeline(this.mipPipeline)
        pass.setBindGroup(0, bg)
        pass.draw(3, 1, 0, 0)
        pass.end()
      }
    }

    device.queue.submit([encoder.finish()])
    tempUploadTex?.destroy()

    const lumaW = Math.min(Math.max(Math.round(width / 8), 32), 512)
    const lumaH = Math.min(Math.max(Math.round(height / 8), 32), 512)
    this.lumaTmpTex = device.createTexture({
      size: [lumaW, lumaH, 1],
      format: 'rgba16float',
      usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING,
    })
    this.lumaFinalTex = device.createTexture({
      size: [lumaW, lumaH, 1],
      format: 'rgba16float',
      usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING,
    })

    const workScale = Math.min(1, HIST_WORK_MAX_DIM / Math.max(width, height))
    this.workW = Math.max(32, Math.round(width * workScale))
    this.workH = Math.max(32, Math.round(height * workScale))
    this.workTex = device.createTexture({
      size: [this.workW, this.workH, 1],
      format: 'rgba16float',
      usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING,
    })

    // 绑定完整 Mipmap 链供 `textureSampleGrad` + 各向异性过滤自动择层
    const srcView = this.srcTex.createView()
    const lumaView = this.lumaFinalTex.createView()
    const lutView = this.lutTex.createView()
    const workView = this.workTex.createView()

    this.developBgPreview = device.createBindGroup({
      layout: this.developBgl,
      entries: [
        { binding: 0, resource: { buffer: this.developUniformBuf! } },
        { binding: 1, resource: srcView },
        { binding: 2, resource: lumaView },
        { binding: 3, resource: lutView },
        { binding: 4, resource: this.anisoSampler },
      ],
    })
    this.developBgWork = device.createBindGroup({
      layout: this.developBgl,
      entries: [
        { binding: 0, resource: { buffer: this.workUniformBuf! } },
        { binding: 1, resource: srcView },
        { binding: 2, resource: lumaView },
        { binding: 3, resource: lutView },
        { binding: 4, resource: this.anisoSampler },
      ],
    })
    this.histBg = device.createBindGroup({
      layout: this.histBgl,
      entries: [
        { binding: 0, resource: workView },
        { binding: 1, resource: { buffer: this.histStorageBuf! } },
      ],
    })
  }

  /// 严格按屏幕真实 `devicePixelRatio` 同步物理像素尺寸（不设 `≤ 2` 阉割，兼容 250%/300% 4K 笔记本）
  resize(cssWidth: number, cssHeight: number): void {
    const dpr = Math.max(window.devicePixelRatio || 1, 1)
    const pxW = Math.min(Math.max(1, Math.round(cssWidth * dpr)), this.maxTextureDim)
    const pxH = Math.min(Math.max(1, Math.round(cssHeight * dpr)), this.maxTextureDim)
    if (this.canvas.width !== pxW || this.canvas.height !== pxH) {
      this.canvas.width = pxW
      this.canvas.height = pxH
    }
  }

  /// 执行一帧 60fps 实时渲染，并按节流计划异步刷新双区直方图
  render(state: PreviewRenderState, updateHistogram = true): GeometryLayout | null {
    const device = this.device
    const context = this.context
    if (
      this.disposed ||
      !device ||
      !context ||
      !this.currentMeta ||
      !this.previewPipeline ||
      !this.developBgPreview ||
      !this.developUniformBuf
    ) {
      return null
    }

    this.lastState = state
    this.resize(state.cssWidth, state.cssHeight)

    // 1. 若胶片模式或源图变化，刷新 1/8 局部亮度高斯模糊（通常只执行一次）
    this.ensureLocalLumaFresh(state.params)

    // 2. 若曲线控制点变化，更新 1024×1 RGBA16F LUT
    this.ensureCurveLutFresh(state.params)

    // 3. 计算几何布局与视口 NDC 变换矩阵（与原图尺寸保持同一视觉缩放基准）
    const geom = computeGeometryLayout(
      this.currentMeta.origWidth,
      this.currentMeta.origHeight,
      state.params.geometry,
    )
    const dispW = state.cropOverlayMode ? geom.rotatedWidth : geom.outputWidth
    const dispH = state.cropOverlayMode ? geom.rotatedHeight : geom.outputHeight
    const cssW = Math.max(state.cssWidth, 1)
    const cssH = Math.max(state.cssHeight, 1)
    const viewportXform: [number, number, number, number] = [
      (dispW * state.scale) / cssW,
      (dispH * state.scale) / cssH,
      (state.tx * 2) / cssW,
      -(state.ty * 2) / cssH,
    ]

    packDevelopUniforms(
      {
        params: state.params,
        curveSlopes: this.lastCurveSlopes,
        geom,
        sourceIsHdr: this.currentMeta.isNativeHdr,
        hdrCanvasActive: this.capabilities.hdrCanvasActive,
        bypassEdits: state.bypassEdits,
        showClipping: state.showClipping,
        cropOverlayMode: state.cropOverlayMode,
        viewportXform,
      },
      this.uniformScratch,
    )
    device.queue.writeBuffer(this.developUniformBuf, 0, this.uniformScratch.buffer)

    const encoder = device.createCommandEncoder()
    const textureView = context.getCurrentTexture().createView()
    const pass = encoder.beginRenderPass({
      colorAttachments: [
        {
          view: textureView,
          clearValue: { r: 0, g: 0, b: 0, a: 0 },
          loadOp: 'clear',
          storeOp: 'store',
        },
      ],
    })
    pass.setPipeline(this.previewPipeline)
    pass.setBindGroup(0, this.developBgPreview)
    pass.draw(6, 1, 0, 0)
    pass.end()
    device.queue.submit([encoder.finish()])

    if (updateHistogram && this.onHistogramCb) {
      this.scheduleHistogram(state, geom)
    }

    return geom
  }

  private ensureLocalLumaFresh(params: EditParams): void {
    const device = this.device
    if (
      !device ||
      !this.srcTex ||
      !this.lumaTmpTex ||
      !this.lumaFinalTex ||
      !this.blurBgl ||
      !this.blurHPipeline ||
      !this.blurVPipeline ||
      !this.blurHUniformBuf ||
      !this.blurVUniformBuf ||
      !this.linearSampler
    ) {
      return
    }
    const sig = `${params.film.mode}:${params.film.baseRgb.join(',')}`
    if (sig === this.lastBlurSignature) return
    this.lastBlurSignature = sig

    const lumaW = this.lumaFinalTex.width
    const lumaH = this.lumaFinalTex.height
    const modeF = params.film.mode === 'negative_linear' ? 1.0 : 0.0
    const hData = new Float32Array([
      1.5 / lumaW,
      0,
      modeF,
      0,
      params.film.baseRgb[0],
      params.film.baseRgb[1],
      params.film.baseRgb[2],
      0,
    ])
    const vData = new Float32Array([
      0,
      1.5 / lumaH,
      modeF,
      0,
      params.film.baseRgb[0],
      params.film.baseRgb[1],
      params.film.baseRgb[2],
      0,
    ])
    device.queue.writeBuffer(this.blurHUniformBuf, 0, hData.buffer)
    device.queue.writeBuffer(this.blurVUniformBuf, 0, vData.buffer)

    const bgH = device.createBindGroup({
      layout: this.blurBgl,
      entries: [
        { binding: 0, resource: { buffer: this.blurHUniformBuf } },
        { binding: 1, resource: this.srcTex.createView({ baseMipLevel: 0, mipLevelCount: 1 }) },
        { binding: 2, resource: this.linearSampler },
      ],
    })
    const bgV = device.createBindGroup({
      layout: this.blurBgl,
      entries: [
        { binding: 0, resource: { buffer: this.blurVUniformBuf } },
        { binding: 1, resource: this.lumaTmpTex.createView() },
        { binding: 2, resource: this.linearSampler },
      ],
    })

    const enc = device.createCommandEncoder()
    const passH = enc.beginRenderPass({
      colorAttachments: [
        {
          view: this.lumaTmpTex.createView(),
          loadOp: 'clear',
          storeOp: 'store',
          clearValue: { r: 0, g: 0, b: 0, a: 1 },
        },
      ],
    })
    passH.setPipeline(this.blurHPipeline)
    passH.setBindGroup(0, bgH)
    passH.draw(3, 1, 0, 0)
    passH.end()

    const passV = enc.beginRenderPass({
      colorAttachments: [
        {
          view: this.lumaFinalTex.createView(),
          loadOp: 'clear',
          storeOp: 'store',
          clearValue: { r: 0, g: 0, b: 0, a: 1 },
        },
      ],
    })
    passV.setPipeline(this.blurVPipeline)
    passV.setBindGroup(0, bgV)
    passV.draw(3, 1, 0, 0)
    passV.end()

    device.queue.submit([enc.finish()])
  }

  private ensureCurveLutFresh(params: EditParams): void {
    const device = this.device
    if (!device || !this.lutTex) return
    const sig = JSON.stringify([
      params.curve.rgb,
      params.curve.red,
      params.curve.green,
      params.curve.blue,
    ])
    if (sig === this.lastCurveSignature) return
    this.lastCurveSignature = sig

    const { data, slopes } = buildCurveLutRgba16f(params.curve)
    this.lastCurveSlopes = slopes
    device.queue.writeTexture(
      { texture: this.lutTex },
      data.buffer,
      { bytesPerRow: CURVE_LUT_SIZE * 8, rowsPerImage: 1 },
      [CURVE_LUT_SIZE, 1, 1],
    )
  }

  private scheduleHistogram(state: PreviewRenderState, geom: GeometryLayout): void {
    const now = performance.now()
    const elapsed = now - this.histLastRunAt
    if (this.histReadInFlight) {
      this.histPendingRequest = true
      return
    }
    if (elapsed < 55) {
      if (this.histTimer === null) {
        this.histTimer = window.setTimeout(() => {
          this.histTimer = null
          if (this.lastState && this.currentMeta) {
            const g = computeGeometryLayout(
              this.currentMeta.origWidth,
              this.currentMeta.origHeight,
              this.lastState.params.geometry,
            )
            this.runHistogramNow(this.lastState, g)
          }
        }, 55 - elapsed)
      }
      return
    }
    this.runHistogramNow(state, geom)
  }

  private runHistogramNow(state: PreviewRenderState, geom: GeometryLayout): void {
    const device = this.device
    if (
      this.disposed ||
      !device ||
      !this.currentMeta ||
      !this.workTex ||
      !this.workLinearPipeline ||
      !this.developBgWork ||
      !this.workUniformBuf ||
      !this.histPipeline ||
      !this.histBg ||
      !this.histStorageBuf ||
      !this.histStagingBuf ||
      this.histReadInFlight
    ) {
      return
    }

    this.histReadInFlight = true
    this.histPendingRequest = false
    this.histLastRunAt = performance.now()

    // 直方图始终统计当前有效裁切后的真实 Linear Display P3 像素（含 >1.0 HDR）
    packDevelopUniforms(
      {
        params: state.params,
        curveSlopes: this.lastCurveSlopes,
        geom,
        sourceIsHdr: this.currentMeta.isNativeHdr,
        hdrCanvasActive: true,
        bypassEdits: state.bypassEdits,
        showClipping: false,
        cropOverlayMode: false,
        viewportXform: [1, 1, 0, 0],
      },
      this.workUniformScratch,
    )
    device.queue.writeBuffer(this.workUniformBuf, 0, this.workUniformScratch.buffer)
    device.queue.writeBuffer(this.histStorageBuf, 0, this.histZeroData.buffer)

    const enc = device.createCommandEncoder()
    const rpass = enc.beginRenderPass({
      colorAttachments: [
        {
          view: this.workTex.createView(),
          loadOp: 'clear',
          storeOp: 'store',
          clearValue: { r: 0, g: 0, b: 0, a: 0 },
        },
      ],
    })
    rpass.setPipeline(this.workLinearPipeline)
    rpass.setBindGroup(0, this.developBgWork)
    rpass.draw(3, 1, 0, 0)
    rpass.end()

    const cpass = enc.beginComputePass()
    cpass.setPipeline(this.histPipeline)
    cpass.setBindGroup(0, this.histBg)
    cpass.dispatchWorkgroups(Math.ceil(this.workW / 16), Math.ceil(this.workH / 16))
    cpass.end()

    enc.copyBufferToBuffer(this.histStorageBuf, 0, this.histStagingBuf, 0, HIST_BYTE_SIZE)
    device.queue.submit([enc.finish()])

    const staging = this.histStagingBuf
    staging
      .mapAsync(GPUMapMode.READ)
      .then(() => {
        if (this.disposed) {
          staging.unmap()
          return
        }
        const raw = new Uint32Array(staging.getMappedRange().slice(0))
        staging.unmap()

        const red = raw.subarray(0, HIST_BINS_PER_CHANNEL)
        const green = raw.subarray(HIST_BINS_PER_CHANNEL, HIST_BINS_PER_CHANNEL * 2)
        const blue = raw.subarray(HIST_BINS_PER_CHANNEL * 2, HIST_BINS_PER_CHANNEL * 3)
        const luma = raw.subarray(HIST_BINS_PER_CHANNEL * 3, HIST_BINS_PER_CHANNEL * 4)

        let totalPixels = 0
        let hasHdrPixels = false
        let maxHdrBin = 0
        for (let i = 0; i < HIST_BINS_PER_CHANNEL; i++) {
          totalPixels += luma[i]
          if (i >= 256 && (red[i] > 0 || green[i] > 0 || blue[i] > 0 || luma[i] > 0)) {
            hasHdrPixels = true
            maxHdrBin = i - 255
          }
        }
        const maxObservedStops = hasHdrPixels ? (maxHdrBin / 128) * 4.0 : 0

        this.onHistogramCb?.({
          red,
          green,
          blue,
          luma,
          totalPixels,
          hasHdrPixels,
          maxObservedStops,
        })
      })
      .catch(() => {
        // 设备销毁或切图期间取消忽略
      })
      .finally(() => {
        this.histReadInFlight = false
        if (!this.disposed && this.histPendingRequest && this.lastState && this.currentMeta) {
          const g = computeGeometryLayout(
            this.currentMeta.origWidth,
            this.currentMeta.origHeight,
            this.lastState.params.geometry,
          )
          this.runHistogramNow(this.lastState, g)
        }
      })
  }

  /// 释放当前照片的 GPU 纹理与绑定组并清屏，但保留 `GPUDevice` 与已编译管线常驻，
  /// 下次打开单图时零重新初始化开销。
  clearSource(): void {
    if (this.histTimer !== null) {
      window.clearTimeout(this.histTimer)
      this.histTimer = null
    }
    this.histPendingRequest = false
    this.srcTex?.destroy()
    this.lumaTmpTex?.destroy()
    this.lumaFinalTex?.destroy()
    this.workTex?.destroy()
    this.srcTex = null
    this.lumaTmpTex = null
    this.lumaFinalTex = null
    this.workTex = null
    this.developBgPreview = null
    this.developBgWork = null
    this.histBg = null
    this.currentMeta = null
    this.lastBlurSignature = ''
    this.lastState = null

    if (!this.disposed && this.device && this.context && this.canvas.width > 0 && this.canvas.height > 0) {
      try {
        const encoder = this.device.createCommandEncoder()
        const pass = encoder.beginRenderPass({
          colorAttachments: [
            {
              view: this.context.getCurrentTexture().createView(),
              clearValue: { r: 0, g: 0, b: 0, a: 0 },
              loadOp: 'clear',
              storeOp: 'store',
            },
          ],
        })
        pass.end()
        this.device.queue.submit([encoder.finish()])
      } catch {
        // 画布隐藏或尚未配置尺寸时忽略清屏异常
      }
    }
  }

  destroy(): void {
    this.disposed = true
    if (this.histTimer !== null) {
      window.clearTimeout(this.histTimer)
      this.histTimer = null
    }
    this.srcTex?.destroy()
    this.lumaTmpTex?.destroy()
    this.lumaFinalTex?.destroy()
    this.workTex?.destroy()
    this.lutTex?.destroy()
    this.ingestUniformBuf?.destroy()
    this.mipUniformBuf?.destroy()
    this.developUniformBuf?.destroy()
    this.workUniformBuf?.destroy()
    this.blurHUniformBuf?.destroy()
    this.blurVUniformBuf?.destroy()
    this.histStorageBuf?.destroy()
    this.histStagingBuf?.destroy()
    this.device?.destroy()
    this.device = null
    this.context = null
  }
}
