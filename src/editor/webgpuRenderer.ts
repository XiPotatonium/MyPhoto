// WebGPU 统一 HDR 实时渲染引擎 + GPU 显存纹理滑动缓存池 + Mitchell Mipmap 金字塔 + Compute 双区直方图。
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
  float16BitsToFloat32,
  packDevelopUniforms,
  type GeometryLayout,
} from './math'
import type { ParsedEditSourcePacket } from './sourcePacket'
import type { DualZoneHistogram, EditParams, EditSourceMeta, FilmParams } from './types'

const HIST_BINS_PER_CHANNEL = 384
const HIST_TOTAL_U32 = HIST_BINS_PER_CHANNEL * 4
const HIST_BYTE_SIZE = HIST_TOTAL_U32 * 4
const HIST_WORK_MAX_DIM = 384
const MAX_MIP_SLOTS = 16
const MIP_UNIFORM_STRIDE = 256

/// GPU 显存纹理滑动缓存预算：
/// - 常规 135 胶片扫描（~70 MB/张）可在 512 MB 软上限内保活 6–7 张；
/// - 24MP 大图（~256 MB/张）在 850 MB 硬上限内稳保「上一张 + 当前 + 下一张」共 3 张瞬切；
/// - 48MP 超大扫描（~512 MB/张）保底留 2 张（当前 + 下一张），避免撑爆中小显存。
const GPU_CACHE_SOFT_BYTES = 512 * 1024 * 1024
const GPU_CACHE_HARD_BYTES = 850 * 1024 * 1024

export type DecodedSourceInput =
  | { kind: 'bitmap'; bitmap: ImageBitmap; meta: EditSourceMeta }
  | { kind: 'mpes'; packet: ParsedEditSourcePacket }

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

interface CachedGpuSource {
  filePath: string
  meta: EditSourceMeta
  srcTex: GPUTexture
  lumaTmpTex: GPUTexture
  lumaFinalTex: GPUTexture
  workTex: GPUTexture
  workW: number
  workH: number
  developBgPreview: GPUBindGroup
  developBgWork: GPUBindGroup
  histBg: GPUBindGroup
  lastBlurSignature: string
  vramBytes: number
}

const DEFAULT_FILM_PARAMS: FilmParams = {
  mode: 'positive',
  baseRgb: [1, 1, 1],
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

  // GPU Ingest（ImageBitmap / RGBA8 / RGBA16U → Linear P3 Mip 0）+ Mitchell Mipmap 金字塔管线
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

  // 显存纹理滑动缓存池（Map 插入顺序即 LRU 顺序，末端最新）
  private gpuCache = new Map<string, CachedGpuSource>()
  private totalVramBytes = 0
  private activeSlot: CachedGpuSource | null = null

  private histStorageBuf: GPUBuffer | null = null
  private histStagingBuf: GPUBuffer | null = null
  private histZeroData = new Uint32Array(HIST_TOTAL_U32)
  private histReadInFlight = false
  private histPendingRequest = false
  private histLastRunAt = 0
  private histTimer: number | null = null
  private onHistogramCb: ((hist: DualZoneHistogram) => void) | null = null

  private lastCurveSignature = ''
  private lastCurveSlopes: [number, number, number, number] = [1, 1, 1, 1]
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

  hasCachedSource(filePath: string): boolean {
    return this.gpuCache.has(filePath)
  }

  getCachedMeta(filePath: string): EditSourceMeta | null {
    return this.gpuCache.get(filePath)?.meta ?? null
  }

  /// O(1) 激活显存缓存池中已就绪的照片纹理（0 IPC、0 解码、0 上传，单帧直出）
  activateCachedSource(filePath: string): EditSourceMeta | null {
    const slot = this.gpuCache.get(filePath)
    if (!slot) return null
    // 刷新 LRU 热度到队尾
    this.gpuCache.delete(filePath)
    this.gpuCache.set(filePath, slot)
    this.activeSlot = slot
    return slot.meta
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

    // 0. GPU 源图 Ingest（ImageBitmap / RGBA8 / RGBA16U → Linear P3）+ Mitchell Mipmap 金字塔管线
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

  private destroySlot(slot: CachedGpuSource): void {
    slot.srcTex.destroy()
    slot.lumaTmpTex.destroy()
    slot.lumaFinalTex.destroy()
    slot.workTex.destroy()
  }

  private putCacheSlot(slot: CachedGpuSource, protectKey: string | null): void {
    const existing = this.gpuCache.get(slot.filePath)
    if (existing) {
      this.totalVramBytes = Math.max(0, this.totalVramBytes - existing.vramBytes)
      this.gpuCache.delete(slot.filePath)
      this.destroySlot(existing)
    }

    this.gpuCache.set(slot.filePath, slot)
    this.totalVramBytes += slot.vramBytes

    // 按显存字节预算逐出最久未用的非活跃槽位：常规 6–7 张，24MP 稳保 3 张，48MP 保底 2 张
    for (const [key, entry] of this.gpuCache) {
      const overSoft = this.gpuCache.size > 3 && this.totalVramBytes > GPU_CACHE_SOFT_BYTES
      const overHard = this.gpuCache.size > 2 && this.totalVramBytes > GPU_CACHE_HARD_BYTES
      if (!overSoft && !overHard) break
      if (entry === this.activeSlot || key === protectKey || key === slot.filePath) {
        continue
      }
      this.gpuCache.delete(key)
      this.totalVramBytes = Math.max(0, this.totalVramBytes - entry.vramBytes)
      this.destroySlot(entry)
    }
  }

  /// 构建一个完整的显存槽位（Ingest 线性化 + 4×4 Mitchell Mipmap 金字塔 + 绑定组）
  private buildGpuSourceSlot(filePath: string, input: DecodedSourceInput): CachedGpuSource | null {
    const device = this.device
    if (
      this.disposed ||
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
      if (input.kind === 'bitmap') input.bitmap.close()
      return null
    }

    const meta = input.kind === 'bitmap' ? input.meta : input.packet.meta
    const { width, height } = meta
    const mipLevelCount = Math.min(
      Math.floor(Math.log2(Math.max(width, height, 1))) + 1,
      MAX_MIP_SLOTS + 1,
    )

    const srcTex = device.createTexture({
      size: [width, height, 1],
      mipLevelCount,
      format: 'rgba16float',
      usage:
        GPUTextureUsage.TEXTURE_BINDING |
        GPUTextureUsage.COPY_DST |
        GPUTextureUsage.COPY_SRC |
        GPUTextureUsage.RENDER_ATTACHMENT,
    })

    let tempUploadTex: GPUTexture | null = null
    const encoder = device.createCommandEncoder()

    if (input.kind === 'bitmap') {
      // 普通 8-bit sRGB 快路径：ImageBitmap 零拷贝进 rgba8unorm，再用同一套 fs_ingest_u8 精确转 Linear Display P3
      tempUploadTex = device.createTexture({
        size: [width, height, 1],
        format: 'rgba8unorm',
        usage:
          GPUTextureUsage.TEXTURE_BINDING |
          GPUTextureUsage.COPY_DST |
          GPUTextureUsage.RENDER_ATTACHMENT,
      })
      device.queue.copyExternalImageToTexture(
        { source: input.bitmap, flipY: false },
        { texture: tempUploadTex, colorSpace: 'srgb', premultipliedAlpha: false },
        [width, height],
      )
      const uData = new Uint32Array([1, 0, 0, 0])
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
            view: srcTex.createView({ baseMipLevel: 0, mipLevelCount: 1 }),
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
      const { pixelFormat } = input.packet.meta
      if (pixelFormat === 'rgba16f_linear_p3') {
        device.queue.writeTexture(
          { texture: srcTex, mipLevel: 0 },
          input.packet.pixelBytes,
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
          input.packet.pixelBytes,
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
              view: srcTex.createView({ baseMipLevel: 0, mipLevelCount: 1 }),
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
          input.packet.pixelBytes,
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
              view: srcTex.createView({ baseMipLevel: 0, mipLevelCount: 1 }),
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
    }

    // 在 GPU 上逐级生成完整线性光 4×4 Mitchell-Netravali Mipmap 金字塔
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
              resource: srcTex.createView({ baseMipLevel: level - 1, mipLevelCount: 1 }),
            },
          ],
        })
        const pass = encoder.beginRenderPass({
          colorAttachments: [
            {
              view: srcTex.createView({ baseMipLevel: level, mipLevelCount: 1 }),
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
    if (input.kind === 'bitmap') {
      input.bitmap.close()
    }

    const lumaW = Math.min(Math.max(Math.round(width / 8), 32), 512)
    const lumaH = Math.min(Math.max(Math.round(height / 8), 32), 512)
    const lumaTmpTex = device.createTexture({
      size: [lumaW, lumaH, 1],
      format: 'rgba16float',
      usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING,
    })
    const lumaFinalTex = device.createTexture({
      size: [lumaW, lumaH, 1],
      format: 'rgba16float',
      usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING,
    })

    const workScale = Math.min(1, HIST_WORK_MAX_DIM / Math.max(width, height))
    const workW = Math.max(32, Math.round(width * workScale))
    const workH = Math.max(32, Math.round(height * workScale))
    const workTex = device.createTexture({
      size: [workW, workH, 1],
      format: 'rgba16float',
      usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.TEXTURE_BINDING,
    })

    const srcView = srcTex.createView()
    const lumaView = lumaFinalTex.createView()
    const lutView = this.lutTex.createView()
    const workView = workTex.createView()

    const developBgPreview = device.createBindGroup({
      layout: this.developBgl,
      entries: [
        { binding: 0, resource: { buffer: this.developUniformBuf! } },
        { binding: 1, resource: srcView },
        { binding: 2, resource: lumaView },
        { binding: 3, resource: lutView },
        { binding: 4, resource: this.anisoSampler },
      ],
    })
    const developBgWork = device.createBindGroup({
      layout: this.developBgl,
      entries: [
        { binding: 0, resource: { buffer: this.workUniformBuf! } },
        { binding: 1, resource: srcView },
        { binding: 2, resource: lumaView },
        { binding: 3, resource: lutView },
        { binding: 4, resource: this.anisoSampler },
      ],
    })
    const histBg = device.createBindGroup({
      layout: this.histBgl,
      entries: [
        { binding: 0, resource: workView },
        { binding: 1, resource: { buffer: this.histStorageBuf! } },
      ],
    })

    const vramBytes =
      Math.ceil(width * height * 8 * 1.34) + lumaW * lumaH * 16 + workW * workH * 8

    return {
      filePath,
      meta,
      srcTex,
      lumaTmpTex,
      lumaFinalTex,
      workTex,
      workW,
      workH,
      developBgPreview,
      developBgWork,
      histBg,
      lastBlurSignature: '',
      vramBytes,
    }
  }

  /// 上传并立即激活为当前显示源图，同时放入 GPU 滑动缓存池
  uploadAndActivateSource(filePath: string, input: DecodedSourceInput): void {
    const slot = this.buildGpuSourceSlot(filePath, input)
    if (!slot) return
    this.activeSlot = slot
    this.putCacheSlot(slot, filePath)
  }

  /// 后台静默预热指定照片直接进显存（完成 Ingest + Mipmap + 1/8 局部亮度模糊，不干扰当前画面）
  preheatSource(
    filePath: string,
    input: DecodedSourceInput,
    filmParams: FilmParams = DEFAULT_FILM_PARAMS,
  ): void {
    if (this.disposed) {
      if (input.kind === 'bitmap') input.bitmap.close()
      return
    }
    const existing = this.gpuCache.get(filePath)
    const incomingMeta = input.kind === 'bitmap' ? input.meta : input.packet.meta
    if (
      existing &&
      existing.meta.width >= incomingMeta.width &&
      existing.meta.height >= incomingMeta.height
    ) {
      if (input.kind === 'bitmap') input.bitmap.close()
      return
    }

    const slot = this.buildGpuSourceSlot(filePath, input)
    if (!slot) return
    this.ensureLocalLumaFresh(slot, filmParams)
    this.putCacheSlot(slot, this.activeSlot?.filePath ?? null)
  }

  /// 从当前活跃 `srcTex` Mip 0 回读 5×5 Linear Display P3 像素（仅 200 字节，< 0.5ms），
  /// 供白平衡/负片片基吸管使用，彻底免去 JS 堆常驻上百 MB 原始像素。
  async sampleLinearRgb5x5(u: number, v: number): Promise<[number, number, number] | null> {
    const device = this.device
    const slot = this.activeSlot
    if (this.disposed || !device || !slot) return null

    const { width, height } = slot.meta
    const cx = Math.min(Math.max(Math.round(u * (width - 1)), 0), width - 1)
    const cy = Math.min(Math.max(Math.round(v * (height - 1)), 0), height - 1)
    const x0 = Math.max(0, cx - 2)
    const y0 = Math.max(0, cy - 2)
    const copyW = Math.min(width - 1, cx + 2) - x0 + 1
    const copyH = Math.min(height - 1, cy + 2) - y0 + 1
    if (copyW <= 0 || copyH <= 0) return null

    const bytesPerRow = 256
    const staging = device.createBuffer({
      size: bytesPerRow * copyH,
      usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
    })

    try {
      const encoder = device.createCommandEncoder()
      encoder.copyTextureToBuffer(
        { texture: slot.srcTex, mipLevel: 0, origin: [x0, y0, 0] },
        { buffer: staging, bytesPerRow, rowsPerImage: copyH },
        [copyW, copyH, 1],
      )
      device.queue.submit([encoder.finish()])
      await staging.mapAsync(GPUMapMode.READ)
      if (this.disposed) {
        staging.unmap()
        return null
      }

      const rawU16 = new Uint16Array(staging.getMappedRange())
      const rowStrideU16 = bytesPerRow / 2
      let sr = 0
      let sg = 0
      let sb = 0
      let count = 0
      for (let row = 0; row < copyH; row++) {
        for (let col = 0; col < copyW; col++) {
          const idx = row * rowStrideU16 + col * 4
          sr += Math.max(float16BitsToFloat32(rawU16[idx]), 0)
          sg += Math.max(float16BitsToFloat32(rawU16[idx + 1]), 0)
          sb += Math.max(float16BitsToFloat32(rawU16[idx + 2]), 0)
          count += 1
        }
      }
      staging.unmap()
      if (count === 0) return [0.5, 0.5, 0.5]
      return [sr / count, sg / count, sb / count]
    } catch {
      return null
    } finally {
      staging.destroy()
    }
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
    const slot = this.activeSlot
    if (
      this.disposed ||
      !device ||
      !context ||
      !slot ||
      !this.previewPipeline ||
      !this.developUniformBuf
    ) {
      return null
    }

    this.lastState = state
    this.resize(state.cssWidth, state.cssHeight)

    // 1. 若胶片模式或源图尚未算局部亮度模糊，刷新 1/8 局部亮度（预热命中时直接跳过）
    this.ensureLocalLumaFresh(slot, state.params.film)

    // 2. 若曲线控制点变化，更新 1024×1 RGBA16F LUT
    this.ensureCurveLutFresh(state.params)

    // 3. 计算几何布局与视口 NDC 变换矩阵（与原图尺寸保持同一视觉缩放基准）
    const geom = computeGeometryLayout(
      slot.meta.origWidth,
      slot.meta.origHeight,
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
        sourceIsHdr: slot.meta.isNativeHdr,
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
    pass.setBindGroup(0, slot.developBgPreview)
    pass.draw(6, 1, 0, 0)
    pass.end()
    device.queue.submit([encoder.finish()])

    if (updateHistogram && this.onHistogramCb) {
      this.scheduleHistogram(state, geom)
    }

    return geom
  }

  private ensureLocalLumaFresh(slot: CachedGpuSource, film: FilmParams): void {
    const device = this.device
    if (
      !device ||
      !this.blurBgl ||
      !this.blurHPipeline ||
      !this.blurVPipeline ||
      !this.blurHUniformBuf ||
      !this.blurVUniformBuf ||
      !this.linearSampler
    ) {
      return
    }
    const sig = `${film.mode}:${film.baseRgb.join(',')}`
    if (sig === slot.lastBlurSignature) return
    slot.lastBlurSignature = sig

    const lumaW = slot.lumaFinalTex.width
    const lumaH = slot.lumaFinalTex.height
    const modeF = film.mode === 'negative_linear' ? 1.0 : 0.0
    const hData = new Float32Array([
      1.5 / lumaW,
      0,
      modeF,
      0,
      film.baseRgb[0],
      film.baseRgb[1],
      film.baseRgb[2],
      0,
    ])
    const vData = new Float32Array([
      0,
      1.5 / lumaH,
      modeF,
      0,
      film.baseRgb[0],
      film.baseRgb[1],
      film.baseRgb[2],
      0,
    ])
    device.queue.writeBuffer(this.blurHUniformBuf, 0, hData.buffer)
    device.queue.writeBuffer(this.blurVUniformBuf, 0, vData.buffer)

    const bgH = device.createBindGroup({
      layout: this.blurBgl,
      entries: [
        { binding: 0, resource: { buffer: this.blurHUniformBuf } },
        { binding: 1, resource: slot.srcTex.createView({ baseMipLevel: 0, mipLevelCount: 1 }) },
        { binding: 2, resource: this.linearSampler },
      ],
    })
    const bgV = device.createBindGroup({
      layout: this.blurBgl,
      entries: [
        { binding: 0, resource: { buffer: this.blurVUniformBuf } },
        { binding: 1, resource: slot.lumaTmpTex.createView() },
        { binding: 2, resource: this.linearSampler },
      ],
    })

    const enc = device.createCommandEncoder()
    const passH = enc.beginRenderPass({
      colorAttachments: [
        {
          view: slot.lumaTmpTex.createView(),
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
          view: slot.lumaFinalTex.createView(),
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
          if (this.lastState && this.activeSlot) {
            const g = computeGeometryLayout(
              this.activeSlot.meta.origWidth,
              this.activeSlot.meta.origHeight,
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
    const slot = this.activeSlot
    if (
      this.disposed ||
      !device ||
      !slot ||
      !this.workLinearPipeline ||
      !this.workUniformBuf ||
      !this.histPipeline ||
      !this.histStorageBuf ||
      !this.histStagingBuf ||
      this.histReadInFlight
    ) {
      return
    }

    this.histReadInFlight = true
    this.histPendingRequest = false
    this.histLastRunAt = performance.now()

    packDevelopUniforms(
      {
        params: state.params,
        curveSlopes: this.lastCurveSlopes,
        geom,
        sourceIsHdr: slot.meta.isNativeHdr,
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
          view: slot.workTex.createView(),
          loadOp: 'clear',
          storeOp: 'store',
          clearValue: { r: 0, g: 0, b: 0, a: 0 },
        },
      ],
    })
    rpass.setPipeline(this.workLinearPipeline)
    rpass.setBindGroup(0, slot.developBgWork)
    rpass.draw(3, 1, 0, 0)
    rpass.end()

    const cpass = enc.beginComputePass()
    cpass.setPipeline(this.histPipeline)
    cpass.setBindGroup(0, slot.histBg)
    cpass.dispatchWorkgroups(Math.ceil(slot.workW / 16), Math.ceil(slot.workH / 16))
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
        if (!this.disposed && this.histPendingRequest && this.lastState && this.activeSlot) {
          const g = computeGeometryLayout(
            this.activeSlot.meta.origWidth,
            this.activeSlot.meta.origHeight,
            this.lastState.params.geometry,
          )
          this.runHistogramNow(this.lastState, g)
        }
      })
  }

  private clearCanvas(): void {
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
        // 画布隐藏或尚未配置尺寸时忽略
      }
    }
  }

  /// 清空当前画面（不销毁缓存池，防止从网格打开新图时闪过上一张）
  clearActiveScreen(): void {
    if (this.histTimer !== null) {
      window.clearTimeout(this.histTimer)
      this.histTimer = null
    }
    this.histPendingRequest = false
    this.activeSlot = null
    this.lastState = null
    this.clearCanvas()
  }

  /// 退出单图回到网格后释放全部缓存纹理，但保留 `GPUDevice` 与已编译管线常驻
  clearSource(): void {
    this.clearActiveScreen()
    for (const slot of this.gpuCache.values()) {
      this.destroySlot(slot)
    }
    this.gpuCache.clear()
    this.totalVramBytes = 0
  }

  destroy(): void {
    this.disposed = true
    if (this.histTimer !== null) {
      window.clearTimeout(this.histTimer)
      this.histTimer = null
    }
    for (const slot of this.gpuCache.values()) {
      this.destroySlot(slot)
    }
    this.gpuCache.clear()
    this.totalVramBytes = 0
    this.activeSlot = null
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
