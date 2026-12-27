export type FilmProcess = 'C-41' | 'B&W' | 'E-6' | 'ECN-2'

export interface FilmStockEntry {
  name: string
  brand: string
  iso: number
  process: FilmProcess
  /// 中英文俗称与检索关键词（如“炮塔”“金200”“富士C100”“5294”“5206”“乐凯”）
  aliases?: string[]
  isCustom?: boolean
  customId?: string
}

export const FILM_PROCESS_LABELS: Record<FilmProcess, { label: string; short: string; keywords: string[] }> = {
  'C-41': { label: '彩色负片', short: 'C-41', keywords: ['彩负', '彩色负片', '彩色', 'c41', 'c-41', 'color'] },
  'B&W': { label: '黑白胶片', short: 'B&W', keywords: ['黑白', 'bw', 'b&w', 'mono', '黑白负片'] },
  'E-6': { label: '彩色反转', short: 'E-6', keywords: ['反转', '反转片', '正片', '幻灯', 'e6', 'e-6', 'slide', 'chrome'] },
  'ECN-2': { label: '电影胶片', short: 'ECN-2', keywords: ['电影', '电影卷', 'ecn2', 'ecn-2', 'cinema', 'vision'] },
}

/// 精简聚焦的主流内置胶卷库（柯达 / 富士 / 伊尔福&哈曼 / CineStill / 福马 / Lomography / 乐凯&上海）
export const BUILTIN_FILM_STOCKS: readonly FilmStockEntry[] = [
  // ── Kodak 柯达（彩负）───────────────────────────────────────────────────────
  { name: 'Kodak Portra 160', brand: 'Kodak', iso: 160, process: 'C-41', aliases: ['柯达', '炮塔', '波特拉', 'portra160'] },
  { name: 'Kodak Portra 400', brand: 'Kodak', iso: 400, process: 'C-41', aliases: ['柯达', '炮塔', '波特拉', 'portra400'] },
  { name: 'Kodak Portra 800', brand: 'Kodak', iso: 800, process: 'C-41', aliases: ['柯达', '炮塔', '波特拉', 'portra800'] },
  { name: 'Kodak Gold 200', brand: 'Kodak', iso: 200, process: 'C-41', aliases: ['柯达', '金200', '金胶卷', 'gold200'] },
  { name: 'Kodak ColorPlus 200', brand: 'Kodak', iso: 200, process: 'C-41', aliases: ['柯达', '全能200', 'colorplus'] },
  { name: 'Kodak UltraMax 400', brand: 'Kodak', iso: 400, process: 'C-41', aliases: ['柯达', 'ultramax', '400'] },
  { name: 'Kodak Ektar 100', brand: 'Kodak', iso: 100, process: 'C-41', aliases: ['柯达', '艾克塔', 'ektar100'] },
  { name: 'Kodak Pro Image 100', brand: 'Kodak', iso: 100, process: 'C-41', aliases: ['柯达', 'proimage', '专业100'] },
  { name: 'Kodak Kodacolor 100', brand: 'Kodak', iso: 100, process: 'C-41', aliases: ['柯达', 'kodacolor100', '柯达彩100'] },
  { name: 'Kodak Kodacolor 200', brand: 'Kodak', iso: 200, process: 'C-41', aliases: ['柯达', 'kodacolor200', '柯达彩200'] },
  { name: 'Kodak AeroColor IV 125', brand: 'Kodak', iso: 125, process: 'C-41', aliases: ['柯达', '航空卷', '圣光', 'aerocolor', '2460'] },
  { name: 'Kodak Portra 160NC', brand: 'Kodak', iso: 160, process: 'C-41', aliases: ['柯达', '炮塔', 'nc'] },
  { name: 'Kodak Portra 160VC', brand: 'Kodak', iso: 160, process: 'C-41', aliases: ['柯达', '炮塔', 'vc'] },
  { name: 'Kodak Portra 400NC', brand: 'Kodak', iso: 400, process: 'C-41', aliases: ['柯达', '炮塔', 'nc'] },
  { name: 'Kodak Portra 400VC', brand: 'Kodak', iso: 400, process: 'C-41', aliases: ['柯达', '炮塔', 'vc'] },

  // ── Kodak 柯达（反转 / 电影 / 黑白）──────────────────────────────────────────
  { name: 'Kodak Ektachrome E100', brand: 'Kodak', iso: 100, process: 'E-6', aliases: ['柯达', 'e100', '反转片'] },
  { name: 'Kodak Ektachrome 100D (5294)', brand: 'Kodak', iso: 100, process: 'E-6', aliases: ['柯达', '5294', '7294', '100d', '电影反转', '反转片'] },
  { name: 'Kodak Ektachrome E100VS', brand: 'Kodak', iso: 100, process: 'E-6', aliases: ['柯达', 'e100vs', '反转片'] },
  { name: 'Kodak Vision3 50D (5203)', brand: 'Kodak', iso: 50, process: 'ECN-2', aliases: ['柯达', '5203', '7203', '电影卷', '50d', 'ahu'] },
  { name: 'Kodak Verita 200D (5206)', brand: 'Kodak', iso: 200, process: 'ECN-2', aliases: ['柯达', '5206', '7206', '200d', 'verita', '电影卷', 'ahu'] },
  { name: 'Kodak Vision3 200T (5213)', brand: 'Kodak', iso: 200, process: 'ECN-2', aliases: ['柯达', '5213', '7213', '电影卷', '200t', 'ahu'] },
  { name: 'Kodak Vision3 250D (5207)', brand: 'Kodak', iso: 250, process: 'ECN-2', aliases: ['柯达', '5207', '7207', '电影卷', '250d', 'ahu'] },
  { name: 'Kodak Vision3 500T (5219)', brand: 'Kodak', iso: 500, process: 'ECN-2', aliases: ['柯达', '5219', '7219', '电影卷', '500t', 'ahu'] },
  { name: 'Kodak Tri-X 400', brand: 'Kodak', iso: 400, process: 'B&W', aliases: ['柯达', 'trix', '400tx', '黑白'] },
  { name: 'Kodak Tri-X 320', brand: 'Kodak', iso: 320, process: 'B&W', aliases: ['柯达', 'trix320', '320txp'] },
  { name: 'Kodak T-Max 100', brand: 'Kodak', iso: 100, process: 'B&W', aliases: ['柯达', 'tmax100', 'tmx'] },
  { name: 'Kodak T-Max 400', brand: 'Kodak', iso: 400, process: 'B&W', aliases: ['柯达', 'tmax400', 'tmy'] },
  { name: 'Kodak T-Max P3200', brand: 'Kodak', iso: 3200, process: 'B&W', aliases: ['柯达', 'tmax3200', 'tmz', 'p3200'] },
  { name: 'Kodak Double-X 5222', brand: 'Kodak', iso: 250, process: 'B&W', aliases: ['柯达', '5222', '黑白电影', 'doublex', 'eastman'] },
  { name: 'Kodak Plus-X 125', brand: 'Kodak', iso: 125, process: 'B&W', aliases: ['柯达', 'plusx', 'px'] },

  // ── Fujifilm 富士（彩负 / 反转 / 电影 / 黑白）────────────────────────────────
  { name: 'Fujifilm C100', brand: 'Fujifilm', iso: 100, process: 'C-41', aliases: ['富士', '富士c100', '富士100', 'fujicolor', 'fujicolor100', 'c100'] },
  { name: 'Fujifilm C200', brand: 'Fujifilm', iso: 200, process: 'C-41', aliases: ['富士', '富士c200', 'fujicolor', 'fujicolor200', 'c200'] },
  { name: 'Fujifilm 200', brand: 'Fujifilm', iso: 200, process: 'C-41', aliases: ['富士', 'fuji200', '富士200'] },
  { name: 'Fujifilm 400', brand: 'Fujifilm', iso: 400, process: 'C-41', aliases: ['富士', 'fuji400', '富士400'] },
  { name: 'Fujifilm Superia 100', brand: 'Fujifilm', iso: 100, process: 'C-41', aliases: ['富士', 'superia100'] },
  { name: 'Fujifilm Superia 200', brand: 'Fujifilm', iso: 200, process: 'C-41', aliases: ['富士', 'superia200'] },
  { name: 'Fujifilm Superia X-TRA 400', brand: 'Fujifilm', iso: 400, process: 'C-41', aliases: ['富士', 'xtra400', 'superia400'] },
  { name: 'Fujifilm Superia Premium 400', brand: 'Fujifilm', iso: 400, process: 'C-41', aliases: ['富士', 'premium400', '日版400'] },
  { name: 'Fujifilm Superia Reala 100', brand: 'Fujifilm', iso: 100, process: 'C-41', aliases: ['富士', 'reala', 'reala100'] },
  { name: 'Fujifilm Superia Venus 800', brand: 'Fujifilm', iso: 800, process: 'C-41', aliases: ['富士', '维纳斯800', 'venus800'] },
  { name: 'Fujifilm Natura 1600', brand: 'Fujifilm', iso: 1600, process: 'C-41', aliases: ['富士', '月光', 'natura1600'] },
  { name: 'Fujifilm Pro 160NS', brand: 'Fujifilm', iso: 160, process: 'C-41', aliases: ['富士', '160ns'] },
  { name: 'Fujifilm Pro 160C', brand: 'Fujifilm', iso: 160, process: 'C-41', aliases: ['富士', '160c'] },
  { name: 'Fujifilm Pro 160S', brand: 'Fujifilm', iso: 160, process: 'C-41', aliases: ['富士', '160s'] },
  { name: 'Fujifilm Pro 400H', brand: 'Fujifilm', iso: 400, process: 'C-41', aliases: ['富士', '400h', '日系青色'] },
  { name: 'Fujifilm Pro 800Z', brand: 'Fujifilm', iso: 800, process: 'C-41', aliases: ['富士', '800z'] },
  { name: 'Fujifilm Industrial 100', brand: 'Fujifilm', iso: 100, process: 'C-41', aliases: ['富士', '业务100', '业务卷100', '業務用100'] },
  { name: 'Fujifilm Industrial 400', brand: 'Fujifilm', iso: 400, process: 'C-41', aliases: ['富士', '业务400', '业务卷400', '業務用400'] },
  { name: 'Fujifilm Eterna 250D', brand: 'Fujifilm', iso: 250, process: 'ECN-2', aliases: ['富士', '电影卷', 'eterna'] },
  { name: 'Fujifilm Eterna 500T', brand: 'Fujifilm', iso: 500, process: 'ECN-2', aliases: ['富士', '电影卷', 'eterna'] },
  { name: 'Fujifilm Velvia 50', brand: 'Fujifilm', iso: 50, process: 'E-6', aliases: ['富士', 'rvp50', '维尔维亚', '反转片'] },
  { name: 'Fujifilm Velvia 100', brand: 'Fujifilm', iso: 100, process: 'E-6', aliases: ['富士', 'rvp100', '反转片'] },
  { name: 'Fujifilm Velvia 100F', brand: 'Fujifilm', iso: 100, process: 'E-6', aliases: ['富士', 'rvp100f', '反转片'] },
  { name: 'Fujifilm Provia 100F', brand: 'Fujifilm', iso: 100, process: 'E-6', aliases: ['富士', 'rdp3', 'rdpiii', '反转片'] },
  { name: 'Fujifilm Provia 400X', brand: 'Fujifilm', iso: 400, process: 'E-6', aliases: ['富士', 'rxp', '400x', '反转片'] },
  { name: 'Fujifilm Astia 100F', brand: 'Fujifilm', iso: 100, process: 'E-6', aliases: ['富士', 'rap', '人像反转'] },
  { name: 'Fujifilm Neopan Acros 100', brand: 'Fujifilm', iso: 100, process: 'B&W', aliases: ['富士', 'acros', '黑白'] },
  { name: 'Fujifilm Neopan Acros 100 II', brand: 'Fujifilm', iso: 100, process: 'B&W', aliases: ['富士', 'acros2', 'acrosii', '黑白'] },
  { name: 'Fujifilm Neopan 400 Presto', brand: 'Fujifilm', iso: 400, process: 'B&W', aliases: ['富士', 'presto', 'neopan400'] },
  { name: 'Fujifilm Neopan 1600 Super Presto', brand: 'Fujifilm', iso: 1600, process: 'B&W', aliases: ['富士', 'neopan1600'] },

  // ── Ilford & Harman 伊尔福 / 哈曼 ──────────────────────────────────────────
  { name: 'Ilford HP5 Plus 400', brand: 'Ilford', iso: 400, process: 'B&W', aliases: ['伊尔福', 'hp5', 'hp5+'] },
  { name: 'Ilford FP4 Plus 125', brand: 'Ilford', iso: 125, process: 'B&W', aliases: ['伊尔福', 'fp4', 'fp4+'] },
  { name: 'Ilford Pan F Plus 50', brand: 'Ilford', iso: 50, process: 'B&W', aliases: ['伊尔福', 'panf', '50'] },
  { name: 'Ilford Delta 100', brand: 'Ilford', iso: 100, process: 'B&W', aliases: ['伊尔福', 'delta100', '三角洲'] },
  { name: 'Ilford Delta 400', brand: 'Ilford', iso: 400, process: 'B&W', aliases: ['伊尔福', 'delta400', '三角洲'] },
  { name: 'Ilford Delta 3200', brand: 'Ilford', iso: 3200, process: 'B&W', aliases: ['伊尔福', 'delta3200', '高感黑白'] },
  { name: 'Ilford XP2 Super 400', brand: 'Ilford', iso: 400, process: 'C-41', aliases: ['伊尔福', 'xp2', 'c41黑白'] },
  { name: 'Ilford SFX 200', brand: 'Ilford', iso: 200, process: 'B&W', aliases: ['伊尔福', 'sfx', '红外'] },
  { name: 'Ilford Ortho Plus 80', brand: 'Ilford', iso: 80, process: 'B&W', aliases: ['伊尔福', 'ortho', '正色'] },
  { name: 'Ilford Pan 100', brand: 'Ilford', iso: 100, process: 'B&W', aliases: ['伊尔福', 'pan100'] },
  { name: 'Ilford Pan 400', brand: 'Ilford', iso: 400, process: 'B&W', aliases: ['伊尔福', 'pan400'] },
  { name: 'Kentmere Pan 100', brand: 'Ilford', iso: 100, process: 'B&W', aliases: ['伊尔福', '哈曼', '肯特梅尔', 'kentmere100'] },
  { name: 'Kentmere Pan 200', brand: 'Ilford', iso: 200, process: 'B&W', aliases: ['伊尔福', '哈曼', '肯特梅尔', 'kentmere200'] },
  { name: 'Kentmere Pan 400', brand: 'Ilford', iso: 400, process: 'B&W', aliases: ['伊尔福', '哈曼', '肯特梅尔', 'kentmere400'] },
  { name: 'Harman Phoenix 200', brand: 'Harman', iso: 200, process: 'C-41', aliases: ['哈曼', '凤凰200', 'phoenix200'] },
  { name: 'Harman Phoenix II 200', brand: 'Harman', iso: 200, process: 'C-41', aliases: ['哈曼', '凤凰2', '凤凰二代', 'phoenix2', 'phoenixii'] },
  { name: 'Harman Phoenix 125', brand: 'Harman', iso: 125, process: 'C-41', aliases: ['哈曼', '凤凰125', 'phoenix125'] },
  { name: 'Harman Red 125', brand: 'Harman', iso: 125, process: 'C-41', aliases: ['哈曼红', '红移', 'redscale', 'harmanred'] },
  { name: 'Harman Switch Azure 125', brand: 'Harman', iso: 125, process: 'C-41', aliases: ['哈曼', 'switch', 'azure', '变色'] },
  { name: 'Ilfocolor 400 Plus', brand: 'Ilford', iso: 400, process: 'C-41', aliases: ['伊尔福彩负', 'ilfocolor'] },

  // ── CineStill ──────────────────────────────────────────────────────────────
  { name: 'CineStill 50D', brand: 'CineStill', iso: 50, process: 'C-41', aliases: ['cinestill', '50d', '电影卷', '去碳'] },
  { name: 'CineStill 400D', brand: 'CineStill', iso: 400, process: 'C-41', aliases: ['cinestill', '400d', '电影卷', '去碳'] },
  { name: 'CineStill 800T', brand: 'CineStill', iso: 800, process: 'C-41', aliases: ['cinestill', '800t', '夜景', '红晕', '电影卷'] },
  { name: 'CineStill BwXX', brand: 'CineStill', iso: 250, process: 'B&W', aliases: ['cinestill', 'bwxx', '5222', '黑白电影'] },

  // ── Foma 福马 ──────────────────────────────────────────────────────────────
  { name: 'Fomapan 100 Classic', brand: 'Foma', iso: 100, process: 'B&W', aliases: ['福马100', 'foma100'] },
  { name: 'Fomapan 200 Creative', brand: 'Foma', iso: 200, process: 'B&W', aliases: ['福马200', 'foma200'] },
  { name: 'Fomapan 400 Action', brand: 'Foma', iso: 400, process: 'B&W', aliases: ['福马400', 'foma400'] },
  { name: 'Foma Ortho 400', brand: 'Foma', iso: 400, process: 'B&W', aliases: ['福马正色', 'fomaortho', 'ortho400'] },
  { name: 'Foma Retropan 320 Soft', brand: 'Foma', iso: 320, process: 'B&W', aliases: ['福马320', 'retropan'] },
  { name: 'Fomapan R 100', brand: 'Foma', iso: 100, process: 'B&W', aliases: ['福马反转', '黑白反转', 'fomar100'] },

  // ── Lomography ─────────────────────────────────────────────────────────────
  { name: 'Lomography Color Negative 100', brand: 'Lomography', iso: 100, process: 'C-41', aliases: ['lomo100', 'cn100'] },
  { name: 'Lomography Color Negative 400', brand: 'Lomography', iso: 400, process: 'C-41', aliases: ['lomo400', 'cn400'] },
  { name: 'Lomography Color Negative 800', brand: 'Lomography', iso: 800, process: 'C-41', aliases: ['lomo800', 'cn800'] },
  { name: 'LomoChrome Purple', brand: 'Lomography', iso: 400, process: 'C-41', aliases: ['lomo紫', '紫调', 'purple'] },
  { name: 'LomoChrome Metropolis', brand: 'Lomography', iso: 400, process: 'C-41', aliases: ['lomo大都会', 'metropolis'] },
  { name: 'LomoChrome Turquoise', brand: 'Lomography', iso: 400, process: 'C-41', aliases: ['lomo绿松石', 'turquoise'] },
  { name: "LomoChrome Color '92", brand: 'Lomography', iso: 400, process: 'C-41', aliases: ['lomo92', 'color92'] },
  { name: "LomoChrome Color '92 Sun-kissed", brand: 'Lomography', iso: 400, process: 'C-41', aliases: ['lomo92', 'sunkissed', '日晒版'] },
  { name: 'LomoChrome Classicolor 200', brand: 'Lomography', iso: 200, process: 'C-41', aliases: ['lomo200', 'classicolor'] },
  { name: 'Lomography Redscale XR 50-200', brand: 'Lomography', iso: 100, process: 'C-41', aliases: ['lomo红移', 'redscale'] },
  { name: 'Lomography Earl Grey 100', brand: 'Lomography', iso: 100, process: 'B&W', aliases: ['lomo伯爵灰', 'earlgrey'] },
  { name: 'Lomography Lady Grey 400', brand: 'Lomography', iso: 400, process: 'B&W', aliases: ['lomo格雷女士', 'ladygrey'] },
  { name: 'Lomography Berlin Kino 400', brand: 'Lomography', iso: 400, process: 'B&W', aliases: ['柏林黑白', 'berlin'] },
  { name: 'Lomography Potsdam Kino 100', brand: 'Lomography', iso: 100, process: 'B&W', aliases: ['波茨坦黑白', 'potsdam'] },
  { name: 'Lomography Babylon Kino 13', brand: 'Lomography', iso: 13, process: 'B&W', aliases: ['巴比伦黑白', 'babylon'] },
  { name: 'Lomography Fantôme Kino 8', brand: 'Lomography', iso: 8, process: 'B&W', aliases: ['魅影黑白', 'fantome', 'iso8'] },
  { name: 'Lomography München 400', brand: 'Lomography', iso: 400, process: 'B&W', aliases: ['慕尼黑黑白', 'munchen'] },
  { name: 'Lomography Mirage 12', brand: 'Lomography', iso: 12, process: 'B&W', aliases: ['海市蜃楼', 'mirage', '正色'] },

  // ── 国产（乐凯 / 上海）───────────────────────────────────────────────────────
  { name: 'Lucky C200', brand: 'Lucky', iso: 200, process: 'C-41', aliases: ['乐凯', '乐凯c200', '乐凯彩负', '国产彩负'] },
  { name: 'Lucky SHD 100', brand: 'Lucky', iso: 100, process: 'B&W', aliases: ['乐凯', '乐凯100', '新乐凯', 'shd100', '国产黑白'] },
  { name: 'Lucky SHD 400', brand: 'Lucky', iso: 400, process: 'B&W', aliases: ['乐凯', '乐凯400', '新乐凯', 'shd400', '国产黑白'] },
  { name: 'Shanghai GP3 100', brand: 'Shanghai', iso: 100, process: 'B&W', aliases: ['上海', '上海100', 'gp3', '国产黑白'] },
  { name: 'Shanghai GP3 400', brand: 'Shanghai', iso: 400, process: 'B&W', aliases: ['上海', '上海400', 'gp3', '国产黑白'] },
] as const

/// 默认展示的 4 款常用起步胶卷（在用户尚无使用历史时作为快捷入口）
export const DEFAULT_QUICK_FILM_NAMES: readonly string[] = [
  'Kodak Portra 400',
  'Kodak Gold 200',
  'Ilford HP5 Plus 400',
  'CineStill 800T',
]

export type FilmFilterTab = 'all' | FilmProcess | 'custom'

/// 组合多词检索胶卷库（支持英文名、中文品牌/俗称、ISO、工艺关键词自由空格组合）
export function searchFilmStocks(
  query: string,
  filter: FilmFilterTab,
  customStocks: readonly FilmStockEntry[],
): FilmStockEntry[] {
  const combined: FilmStockEntry[] = [...customStocks, ...BUILTIN_FILM_STOCKS]

  const filteredByTab = combined.filter(item => {
    if (filter === 'all') return true
    if (filter === 'custom') return !!item.isCustom
    return item.process === filter
  })

  const tokens = query
    .trim()
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)

  if (tokens.length === 0) return filteredByTab

  return filteredByTab.filter(item => {
    const procMeta = FILM_PROCESS_LABELS[item.process]
    const haystack = [
      item.name,
      item.brand,
      String(item.iso),
      `iso${item.iso}`,
      item.process,
      procMeta.label,
      ...procMeta.keywords,
      ...(item.aliases ?? []),
    ]
      .join(' ')
      .toLowerCase()

    return tokens.every(tok => haystack.includes(tok))
  })
}

/// 按名称查找内置或自定义胶卷（用于快速查标称 ISO 与工艺）
export function findFilmStockByName(
  name: string,
  customStocks: readonly FilmStockEntry[],
): FilmStockEntry | null {
  const needle = name.trim().toLowerCase()
  if (!needle) return null
  for (const item of customStocks) {
    if (item.name.toLowerCase() === needle) return item
  }
  for (const item of BUILTIN_FILM_STOCKS) {
    if (item.name.toLowerCase() === needle) return item
  }
  return null
}
