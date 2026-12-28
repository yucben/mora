// Mora — Lightweight Zero-Dependency Bilingual i18n Module (zh / en)
// Strict separation: translates UI chrome & structured backend diagnostics ONLY;
// target English transcripts, dictation diff tokens, weak-form words, keycaps,
// and geek telemetry units (SEG, WPM, DTW, L0-L3, 1.0x) stay verbatim.

export const LOCALE_STORAGE_KEY = 'english_study_locale';
export const VALID_LOCALES = ['zh', 'en'];

let currentLocale = loadInitialLocale();
let currentLabelStyle = readLabelStyleFromUrl();

function normalizeLocale(raw) {
  return raw === 'en' ? 'en' : 'zh';
}

function loadInitialLocale() {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      const saved = window.localStorage.getItem(LOCALE_STORAGE_KEY);
      if (saved === 'zh' || saved === 'en') return saved;
    }
  } catch {
    // Ignore storage access errors in restricted webviews
  }
  return 'zh';
}

function readLabelStyleFromUrl() {
  try {
    if (typeof window !== 'undefined' && window.location) {
      const params = new URLSearchParams(window.location.search);
      return params.get('labelStyle') === 'bilingual' ? 'bilingual' : 'pure';
    }
  } catch {
    // Ignore URL parsing errors
  }
  return 'pure';
}

export function getLocale() {
  return currentLocale;
}

export function setLocale(next) {
  currentLocale = normalizeLocale(next);
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(LOCALE_STORAGE_KEY, currentLocale);
    }
  } catch {
    // Non-fatal
  }
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.lang = currentLocale === 'zh' ? 'zh-CN' : 'en';
  }
  return currentLocale;
}

export function toggleLocale() {
  return setLocale(currentLocale === 'zh' ? 'en' : 'zh');
}

export function getLabelStyle() {
  return currentLabelStyle;
}

export function refreshLabelStyle() {
  currentLabelStyle = readLabelStyleFromUrl();
  return currentLabelStyle;
}

// ============================================================================
// UI Chrome Message Tables (Canonical GLOSSARY.md Alignment)
// ============================================================================
const MESSAGES = {
  zh: {
    'storage.coach': 'AI 精解设置',
    'app.title': 'Mora — 英语精听与极限背诵',

    // Topbar & Shell
    'topbar.clipBadgeTitle': '跳转至精学片段选择 (Ctrl+1)',
    'topbar.loadingClips': '加载片段中...',
    'topbar.noClipSelected': '未选择片段',
    'topbar.noClipsFound': '未找到本地片段',
    'topbar.backendOffline': '本地服务未连接',
    'topbar.stageRailAria': '学习阶段',
    'transcription.done': '整片转写 {percent}%',
    'transcription.priority': '优先转写 {time}',
    'transcription.resume': '继续转写',
    'transcription.ready': '“{title}”已有句段可练',
    'transcription.finished': '整片转写完成',
    'transcription.pinFailed': '未能保存这句的练习版本',
    'progress.complete': '本句完成',
    'progress.unavailable': '无法读取进度',
    'progress.failed': '进度保存失败，请重新打开片段后再试。',
    'topbar.theme': '主题',
    'theme.system': '跟随系统',
    'theme.dark': '深色模式',
    'theme.toDark': '切换到深色模式',
    'theme.toLight': '切换到浅色模式',
    'theme.pin': '已跟随系统，点击固定当前主题',
    'topbar.readingSize': '阅读字号',
    'topbar.small': '小号',
    'topbar.default': '标准',
    'topbar.large': '大号',
    'topbar.speedDownTitle': '减速 (Ctrl+-)',
    'topbar.speedDownAria': '降低语速',
    'topbar.speedPillTitle': '播放语速 (Ctrl+- / Ctrl+=)',
    'topbar.speedUpTitle': '加速 (Ctrl+=)',
    'topbar.speedUpAria': '提高语速',
    'topbar.localeToggleTitle': '切换界面语言：中文 / English',
    'topbar.localeToggleAria': '切换为英文界面',
    'topbar.cmdTriggerTitle': '打开命令面板 (Ctrl+K)',

    // Waveform & Transport
    'waveform.stripAria': '音频波形',
    'waveform.play': '播放',
    'waveform.pause': '暂停',
    'waveform.playTitle': '播放 / 暂停 (Ctrl+Space) · 重播句段 (Tab)',
    'waveform.prevSegTitle': '上一句段 (Alt+←)',
    'waveform.prevSegAria': '上一句段',
    'waveform.nextSegTitle': '下一句段 (Alt+→)',
    'waveform.nextSegAria': '下一句段',

    // Telemetry Bar
    'telemetry.ready': '就绪',
    'telemetry.mode.select': '选片',
    'telemetry.mode.blind': '盲听',
    'telemetry.mode.deep': '精解',
    'telemetry.mode.recite': '背诵',
    'telemetry.mode.unlocked': '已解锁',
    'telemetry.mode.peek': '偷看 L{level}',
    'telemetry.mode.rec': '录音中',
    'telemetry.mode.chorusing': '齐声跟读',
    'telemetry.hint.startBlind': '开始盲听',
    'telemetry.hint.select': '选片',
    'telemetry.hint.commands': '命令面板',
    'telemetry.hint.replay': '重播',
    'telemetry.hint.peekL14': '长按偷看 L1-4',
    'telemetry.hint.unlock': '解锁',
    'telemetry.hint.grade': '批改',
    'telemetry.hint.seg': '切句',
    'telemetry.hint.rewind': '回退 1.5s',
    'telemetry.hint.recite': '去背诵',
    'telemetry.hint.native': '原声',
    'telemetry.hint.record': '录音',
    'telemetry.hint.yours': '自录',
    'telemetry.hint.chorus': '齐声',
    'telemetry.hint.cues': '退提示',

    // Stage 1: Select Clip
    'stage1.unreadable': '暂时无法读取片段「{ids}」。请检查本地文件后重新打开 Mora。',
    'stage1.clipsHeading': '学习库 ({count})',
    'library.search': '搜索标题、频道或来源',
    'library.favorites': '只看收藏',
    'library.favorite': '收藏',
    'library.unfavorite': '取消收藏',
    'library.noMatch': '没有符合条件的内容',
    'library.new': '尚未学习',
    'library.last': '上次学习 {time}',
    'library.start': '开始学习',
    'library.resume': '继续学习',
    'library.details': '详情',
    'library.title': '学习库标题',
    'library.rename': '重命名',
    'library.original': '原标题 · {title}',
    'stage1.startBlindBtn': '开始盲听听写 (Enter)',
    'stage1.noClips': '点击「+ 导入 YouTube」添加第一个练习片段。',
    'stage1.defaultSource': '本地精学片段',
    'stage1.trash': '回收站',
    'stage1.move': '移入回收站',
    'stage1.restore': '恢复',
    'stage1.moved': '已移入回收站',
    'stage1.restored': '已恢复片段',
    'stage1.emptyTrash': '清空回收站',
    'stage1.confirmEmptyTrash': '永久删除回收站中的 {count} 个片段和对应的听写草稿？学习笔记和笔记原声会保留。',
    'stage1.deletePermanently': '永久删除',
    'stage1.emptyTrashFailed': '无法确认是否已全部删除。请核对回收站里剩余的片段。',
    'stage1.trashEmpty': '回收站为空',
    'stage1.trashSize': '回收站中的片段占用 {mb} MiB',
    'stage1.restoreFailed': '恢复失败，请检查片段文件后重试。',
    'stage1.trashFailed': '操作失败，请重试。',
    'stage1.trashRefreshFailed': '暂时无法刷新列表，请重新打开 Mora 检查片段。',
    'stage1.segCount': '{count} 句',
    'stage1.spotCount': '{count} 盲点',
    'stage1.segmentsHeading': '句段列表 ({count})',
    'stage1.hidePreview': '隐藏原文',
    'stage1.previewText': '预览原文',
    'range.continuous': '连续学习',
    'range.custom': '自选时间',
    'range.heading': '练习范围',
    'range.start': '起点',
    'range.end': '终点',
    'range.practice': '练习此范围',
    'range.jump': '从起点连续学',
    'range.empty': '这段时间内没有句段',
    'range.invalid': '请按 50:00 的格式输入时间，起点须早于终点，最晚可选 {end}',
    'stage1.sliceHeading': '切分子片段',
    'stage1.sliceStart': '起始句段',
    'stage1.sliceEnd': '结束句段',
    'stage1.sliceTitleLabel': '新片段标题',
    'stage1.sliceTitlePlaceholder': '{title}（切片）',
    'stage1.sliceSubmit': '创建子片段',
    'stage1.slicePending': '请等待所选范围转写完成',
    'stage1.importYoutubeBtn': '+ 导入 YouTube',
    'stage1.ytPanelTitle': '导入 YouTube',
    'stage1.ytFullHint': '保存完整音频和转写',
    'stage1.ytKeepVideo': '同时保存视频（占用更多空间）',
    'stage1.ytOpenSaved': '打开练习',
    'stage1.ytSaved': '已在学习库中',
    'stage1.ytMissing': '这个视频已从学习库删除。如需再次导入，请重新解析链接。',
    'stage1.ytInTrash': '这个视频在回收站里。恢复后即可继续练习。',
    'status.ytSaved': '已打开“{title}”',
    'stage1.ytCloseTitle': '收起导入面板 (Esc)',
    'stage1.ytUrlPlaceholder': 'https://www.youtube.com/watch?v=...',
    'stage1.ytUrlAria': 'YouTube 视频链接',
    'stage1.ytProbeBtn': '解析视频',
    'stage1.ytProbingBtn': '解析中...',
    'stage1.ytChaptersHeading': '视频章节 ({count})',
    'stage1.ytKindLabel': '类型',
    'stage1.ytTitleLabel': '视频标题',
    'stage1.ytTitlePlaceholder': '输入视频标题...',
    'stage1.ytImportSubmitBtn': '保存到学习库',
    'stage1.ytImportRetryBtn': '重试导入',
    'stage1.ytImportingBtn': '正在导入...',
    'stage1.ytChecking': '正在重新检查导入进度…',
    'stage1.ytProgressUnknown': '暂时无法获取进度，导入可能仍在继续。',
    'stage1.ytReconnect': '重新检查导入进度',
    'stage1.ytStage.starting': '正在启动导入任务...',
    'stage1.ytStage.downloading': '正在下载媒体...',
    'stage1.ytStage.model': '首次导入 · 正在下载语音模型并缓存到本机…',
    'stage1.ytStage.transcribing': '正在本地语音转写...',
    'stage1.ytStage.segmenting': '正在智能切分句段...',
    'stage1.ytStage.writing': '正在保存到学习库...',
    'stage1.ytStage.ready': '本地片段已就绪',
    'stage1.ytStage.failed': '导入失败',
    'stage1.ytErrEmptyUrl': '请输入 YouTube 视频链接',
    'stage1.ytErrInvalidUrl': '链接格式无效：请输入有效的 YouTube 链接（youtube.com / youtu.be）',
    'stage1.ytErrProbeFailed': '视频解析失败。{reason}',
    'stage1.ytErrImportFailed': '导入失败，已保留本次输入。{reason}',
    'stage1.ytFailure.timeout': '等待超时。请稍后重试。',
    'stage1.ytFailure.network': '连接中断。请检查网络后重试。',
    'stage1.ytFailure.service': '服务暂时不可用。请稍后重试。',
    'stage1.ytFailure.forbidden': 'YouTube 限制了访问。请稍后重试或换一个公开视频。',
    'stage1.ytFailure.unavailable': '视频无法播放。请检查链接或换一个视频。',
    'stage1.ytFailure.too_short': '请换一段至少 10 秒的视频。',
    'stage1.ytFailure.live': '暂不支持直播。请等直播结束后再试。',
    'stage1.ytFailure.single_video': '请打开单个视频，再粘贴它的链接。',
    'stage1.ytFailure.interrupted': '找不到上次的导入任务。请点“重试导入”。',
    'stage1.ytFailure.rate_limit': '请求过于频繁。请稍后重试。',
    'stage1.ytFailure.model': '语音模型未就绪。请检查网络后重试。',
    'stage1.ytFailure.no_speech': '未识别到语音。请换一个人声清晰的视频。',
    'stage1.ytFailure.conversion': '无法处理音频。请换一个视频重试。',
    'stage1.ytFailure.storage': '无法保存文件。请检查可用空间和写入权限后重试。',
    'stage1.ytFailure.busy': '另一项任务正在进行。请稍后重试。',
    'stage1.ytFailure.unknown': '请稍后重试或换一个视频。',

    // Stage 2: Blind Dictation
    'stage2.badgeBlind': '盲听',
    'stage2.badgePeek': '偷看 L{level}',
    'stage2.badgeUnlocked': '已解锁',
    'stage2.noSegment': '暂无句段',
    'stage2.modeCloze': '模式：填空',
    'stage2.modeFull': '模式：整句',
    'stage2.peekHoldBtn': '按住偷看',
    'stage2.peekHoldTitle': '按住查看 L1 提示（或按住键盘 Alt 键）',
    'stage2.unlockBtn': '解锁原文 (Alt+U)',
    'stage2.hideBtn': '重新遮蔽 (Alt+U)',
    'stage2.unlockTitle': '软解锁当前句段原文，切换句段自动重新遮蔽 (Alt+U)',
    'stage2.emptyPassed': '已通过',
    'stage2.emptyGuarded': '原文已隐藏',
    'stage2.peekMeta': '临时偷看 · 松开 Alt 立即隐藏',
    'stage2.inputPlaceholder': '写下你听到的英文…',
    'stage2.barReplay': '重播',
    'stage2.barPeek': '+ H / 1–4 逐级偷看',
    'stage2.barGrade': '批改',
    'stage2.barNext': '下一句',
    'stage2.gradeBtn': '批改 (Enter)',
    'stage2.diffPass': '通过{words}{acc}',
    'stage2.diffPassWords': ' · {count} 词',
    'stage2.diffIssues': '{count} 处听写偏差{acc}',
    'stage2.diffNextBtn': '下一句段 (Enter)',
    'stage2.showFeedback': '展开批改详情',
    'stage2.hideFeedback': '收起批改详情',
    'stage2.draftConflict': '两页都改了草稿。现在关闭标签页会丢失输入框里的修改。下方是另一页的版本。',
    'stage2.draftCleared': '另一页已清空草稿。',
    'stage2.keepDraft': '保留本页版本',
    'stage2.useDraft': '改用另一页版本',
    'stage2.diffFailHint': '按 Tab 重听，或切到阶段 3 深度理解 (Ctrl+3)',

    // Study Notes
    'storage.settings': '设置',
    'storage.title': '存储空间',
    'storage.learning': '学习内容',
    'storage.model': '离线资源 · 英语转写模型',
    'storage.cache': '临时缓存',
    'storage.trash': '回收站',
    'storage.external': '由桌面版管理',
    'storage.remove': '移除模型',
    'storage.clear': '清理缓存',
    'storage.review': '查看回收站',
    'storage.confirm': '下次转写时会重新下载英语模型（约 148 MB）。',
    'storage.working': '正在核对存储空间…',
    'storage.done': '已清理',
    'storage.busy': '请等导入或视频解析结束后再试。',
    'storage.failed': '部分文件已变更或正在使用，请稍后重试。',
    'storage.unavailable': '暂时无法读取存储空间，请重新打开设置。',
    'notes.title': '学习笔记',
    'notes.close': '关闭',
    'notes.options': '笔记内容',
    'notes.translation': '附上译文',
    'notes.clearSelection': '取消选文「{text}」',
    'notes.example': '例句',
    'notes.confirmExample': '删除这条例句笔记？',
    'notes.saveSentence': '保存整句',
    'notes.saveSelection': '保存选文',
    'notes.saveHelp': '选中原句或例句中的英文，或直接保存整句 (Ctrl+S)',
    'notes.selectWithin': '请在原句或例句中选中要保存的那一处。',
    'notes.saved': '已保存到学习笔记',
    'notes.unconfirmed': '保存结果确认失败。保持内容不变，再点保存即可重试。',
    'notes.loading': '正在读取学习笔记…',
    'notes.loadFailed': '读取学习笔记失败，请重试。',
    'notes.empty': '还没有学习笔记。在精解中选中英文保存，或直接保存整句。',
    'notes.play': '播放原声',
    'notes.pause': '暂停',
    'notes.audioFailed': '原声播放失败，请重试。',
    'notes.comment': '我的评论',
    'notes.status': '复习状态',
    'notes.pending': '待复习',
    'notes.reviewing': '复习中',
    'notes.mastered': '已掌握',
    'notes.update': '保存更改',
    'notes.updated': '已保存更改',
    'notes.conflict': '其他窗口改过这条评论。你的草稿仍在上方，可对照已保存的评论后再决定。',
    'notes.currentComment': '已保存的评论',
    'notes.useCurrent': '使用已保存的评论',
    'notes.saveMine': '用我的草稿替换',
    'notes.statusConflict': '其他窗口改过复习状态，当前已保存为「{status}」。你的选择仍在上方。',
    'notes.useCurrentStatus': '使用已保存的状态',
    'notes.useCurrentBoth': '使用已保存的评论和状态',
    'notes.saveMyChanges': '保存我的更改',
    'notes.delete': '删除',
    'notes.confirm': '同时删除这条笔记和原声音频？',
    'notes.deleteNow': '确认删除',
    'notes.cancel': '取消',
    'notes.finishRecording': '请先结束录音，再打开学习笔记。',
    'notes.discard': '放弃未保存的更改？',
    'notes.discardNow': '放弃更改',

    // Stage 3: Deep Understanding
    'stage3.selectClipFirst': '请先选择一个精学片段。',
    'dictionary.context': '语境义',
    'dictionary.phrase': '短语词典义',
    'dictionary.senses': '词典义',
    'dictionary.lemma': '原形',
    'dictionary.details': '更多释义',
    'dictionary.close': '关闭释义',
    'dictionary.cambridge': '查剑桥词典 ↗',
    'dictionary.replay': '听原句',
    'dictionary.missing': '基础词典未收录这个词。',
    'dictionary.error': '离线词典加载失败。',
    'dictionary.sources': '词典来源与许可',
    'dictionary.sourcesError': '无法加载来源和许可。',
    'dictionary.question': '追问这个词',
    'stage3.segHeading': '句段 #{id} · {start} – {end}',
    'stage3.replayBtn': '播放整句 (Tab)',
    'stage3.playSelection': '播放选文',
    'questions.translate': '翻译',
    'questions.translatePrompt': '结合上下文翻译这里的英文。',
    'questions.grammar': '讲语法',
    'questions.grammarPrompt': '这部分在句子里起什么作用？',
    'questions.sound': '发音提示',
    'questions.soundPrompt': '连读、弱读和重音要注意什么？',
    'questions.prompt': '选中英文提问，或直接问整句',
    'questions.send': '追问',
    'questions.waiting': '正在回答…',
    'questions.saveHelp': '在「笔记内容」中勾选想保存的回答。',
    'questions.failed': '暂时无法回答，请重试。',
    'questions.changed': '精解设置或原文已更新，请重新打开本句。',
    'questions.show': '显示译文',
    'questions.hide': '隐藏译文',
    'questions.loading': '正在读取译文…',
    'questions.unavailable': '这句还没有译文。可在精解中开启 AI 翻译。',
    'questions.retry': '译文暂时不可用，请重试。',
    'stage3.clipStart': '[片段开头]',
    'stage3.clipEnd': '[片段结尾]',
    'stage3.weakFormsHeading': '弱读与缩读 · Weak Form',
    'stage3.analyzing': '正在分析当前句段...',
    'stage3.coachUnavailable': '精解教练暂不可用：{error}',
    'stage3.contractionTag': '缩读',
    'stage3.noWeakForms': '本句未检出明显弱读或缩读。',
    'stage3.notesHeading': '语块搭配与语流节奏',
    'stage3.noExtraNotes': '本句暂无额外语块或节奏提示。',
    'stage3.selectSegmentNotes': '选择句段后查看深度精解。',
    'stage3.blindspotsHeading': '盲点记录 ({visible}/{total})',
    'stage3.filterSeg': '当前句段 ({count})',
    'stage3.filterClip': '整段片段 ({count})',
    'stage3.hideMarkdown': '隐藏 blindspots.md',
    'stage3.showMarkdown': 'blindspots.md',
    'stage3.phrasePlaceholder': '英语短语或单词...',
    'stage3.notePlaceholder': '写下中文或英文理解笔记...',
    'stage3.addBtn': '添加',
    'stage3.emptySegSpots': '当前句段尚未记录盲点。',
    'stage3.emptyClipSpots': '当前精学片段尚未记录盲点。',
    'stage3.deleteTitle': '删除此盲点',
    'stage3.deleteBtn': '删除',

    // Stage 4: Extreme Recitation
    'stage4.cueL0': 'L0 全文',
    'stage4.cueL1': 'L1 遮弱读',
    'stage4.cueL2': 'L2 关键词',
    'stage4.cueL3': 'L3 全盲背',
    'stage4.cueTabTitle': '退提示 {label} ({key})',
    'stage4.chorusingOn': '齐声跟读：开启 (Alt+C)',
    'stage4.chorusingOff': '齐声跟读循环 (Alt+C)',
    'stage4.chorusingTitle': '自动循环原声并留出 1.5x 等比跟读空隙 (Alt+C)',
    'stage4.chorusingListening': '齐声跟读 · 听原声同步跟读',
    'stage4.chorusingGapRatio': '1.5x 等比跟读空隙',
    'stage4.chorusingSpeakGap': '跟读空隙 · {remain}s / {total}s',
    'stage4.cuesLoading': '正在生成退提示阶梯...',
    'stage4.cuesError': '退提示加载失败：{error}',
    'stage4.cuesEmpty': '请选择句段后开始极限背诵。',
    'stage4.l3BlindPrompt': 'L3 全盲背诵 · 凭记忆脱口而出',
    'stage4.l1MaskedBadge': '已遮蔽 {count} 处弱读功能词 · 开口补全',
    'stage4.recStart': '录音检测 (Alt+R)',
    'stage4.recStop': '停止录音 (Alt+R)',
    'stage4.recAnalyzing': '流利度分析中...',
    'stage4.playSelf': '回放录音 (Alt+M)',
    'stage4.playingSelf': '正在回放录音...',
    'stage4.playNative': '播放原声 (Tab)',
    'stage4.micLabel': '麦克风',
    'stage4.micDefault': '跟随系统默认',
    'stage4.micSaved': '上次选择的麦克风',
    'stage4.micOffline': '上次选择的麦克风（离线）',
    'stage4.micLevel': '输入电平',
    'stage4.micActive': '正在使用 {device}',
    'stage4.micPermission': '首次录音时允许使用麦克风，即可选择设备。',
    'stage4.micIssue.silent': '未录到声音，本次未评分。请检查静音设置或换个麦克风再录。',
    'stage4.micIssue.offline': '所选麦克风已离线。请重新连接或选择其他麦克风。',
    'stage4.micIssue.ended': '录音中断。请检查麦克风连接后重新录音。',
    'stage4.envNative': '原声',
    'stage4.envYours': '自录',
    'stage4.fluencyAnalyzing': '正在进行停顿检测与节奏 DTW 分析...',
    'stage4.fluencyIdle': '按 Alt+R 录制背诵；Rust 本地引擎实时检测语速、句中卡顿、发声占比与节奏 DTW。',
    'stage4.fluencyPass': '流利度通过',
    'stage4.fluencyFail': '流利度待改进',
    'stage4.metricPace': '语速比 ',
    'stage4.metricArticulation': '发声比 ',
    'stage4.metricArticulationRef': '{hyp}% (原声 {ref}%)',
    'stage4.metricDtw': 'DTW ',
    'stage4.metricStalls': '卡顿 ',
    'stage4.fluencyClean': '无卡顿 · 节奏自然流畅',

    // Command Palette
    'palette.aria': '命令面板',
    'palette.placeholder': '输入命令、阶段、片段或语速（支持中英文检索）...',
    'palette.empty': '未找到匹配命令',
    'palette.activeTag': '当前',
    'palette.group.stage': '阶段',
    'palette.group.audio': '音频',
    'palette.group.nav': '导航',
    'palette.group.blind': '盲听',
    'palette.group.deep': '精解',
    'palette.group.recite': '背诵',
    'palette.group.speed': '语速',
    'palette.group.clip': '片段',
    'palette.group.lang': '语言',
    'palette.cmd.stage1': '阶段 1：选择精学片段',
    'palette.cmd.stage2': '阶段 2：盲听听写',
    'palette.cmd.stage3': '阶段 3：深度理解',
    'palette.cmd.stage4': '阶段 4：极限背诵',
    'palette.cmd.replay': '重播当前句段',
    'palette.cmd.playPause': '播放 / 暂停',
    'palette.cmd.rewind': '回退 1.5 秒',
    'palette.cmd.nextSeg': '下一句段',
    'palette.cmd.prevSeg': '上一句段',
    'palette.cmd.toggleCloze': '切换整句 / 填空听写模式（当前：{mode}）',
    'palette.cmd.modeFull': '整句',
    'palette.cmd.modeCloze': '填空',
    'palette.cmd.unlockText': '解锁 / 重新遮蔽当前句段原文',
    'palette.cmd.viewMd': '查看原始 blindspots.md',
    'palette.cmd.chorusing': '开关齐声跟读循环模式',
    'palette.cmd.record': '开始 / 停止麦克风录音检测',
    'palette.cmd.playSelf': '回放我的背诵录音',
    'palette.cmd.toggleLocale': '切换界面语言：中文 / English',
    'palette.cmd.setSpeed': '设置播放语速为 {speed}x',
    'palette.cmd.jumpClip': '切换片段：{title}',
    'palette.cmd.importYoutube': '导入 YouTube 视频',

    // Status Toasts & Errors
    'status.audioError': '音频加载失败：{error}',
    'status.backendFailed': '无法连接本地 study-host 服务：{error}',
    'status.sessionOnly': '本机存储不可用，学习位置、草稿和学习库设置仅在本次打开期间保留。',
    'status.clipLoadFailed': '加载精学片段失败：{error}',
    'status.blindspotsSyncFailed': '同步盲点列表失败：{error}',
    'status.speedSet': '语速已调至 {speed}x',
    'status.hintUnavailable': '提示暂不可用：{error}',
    'status.typeFirst': '请先输入听到的内容，或按住 Alt 临时偷看',
    'status.gradePass': '听写通过 — 按 Enter 或 Ctrl+Enter 进入下一句段',
    'status.gradeIssues': '本次听写有 {count} 处偏差，按 Tab 重听',
    'status.gradeFailed': '听写批改失败：{error}',
    'status.finalSegment': '已是最后一句 — 按 Ctrl+3 进入阶段 3 深度理解',
    'status.recTooShort': '录音过短 — 请多说一会儿再按 Alt+R 停止',
    'status.fluencyPass': '流利度通过 — 按 Alt+M 听自录，按 Tab 对比原声',
    'status.fluencyFlags': '流利度提示：{flags}',
    'status.fluencyFailed': '流利度分析失败：{error}',
    'status.recordingLive': '正在录制，满 4 分钟自动检测流利度。按 Alt+R 可提前结束',
    'status.micUnavailable': '麦克风不可用：{error}',
    'status.micPermissionDenied': '麦克风权限被拒绝',
    'status.micApiUnavailable': '当前环境不支持麦克风 API',
    'status.noRecording': '尚无录音 — 按 Alt+R 录制你的背诵',
    'status.sliceCreated': '已创建子片段 “{title}”',
    'status.sliceFailed': '切分子片段失败：{error}',
    'status.enterPhrase': '请先输入要记录为盲点的短语或单词',
    'status.blindspotSaved': '已保存盲点 “{phrase}”',
    'status.blindspotKept': '已记录“{phrase}”，保留了原备注',
    'status.blindspotChanged': '这条盲点已在别处更改。你的输入还在，请核对后再保存。',
    'stage3.replaceNote': '要替换“{phrase}”的备注吗？\n\n原备注\n{previous}\n\n新备注\n{next}',
    'status.saveFailed': '保存失败：{error}',
    'status.blindspotDeleted': '已删除盲点',
    'status.deleteFailed': '删除失败：{error}',
    'status.localeSwitched': '已切换为中文界面',
    'status.invalidClip': '片段信息不完整',
    'status.ytOpenFailed': '已保存“{title}”，打开失败。请在选片页重新选择。',
    'status.ytRefreshFailed': '已保存“{title}”，片段列表可能不完整。重新打开 Mora 可刷新列表。',
    'status.ytImportDone': '已导入“{title}”',
    'status.ytImportFailed': 'YouTube 导入失败：{error}',
  },

  en: {
    'storage.coach': 'AI coach settings',
    'app.title': 'Mora — Intensive Listening & Recitation',

    // Topbar & Shell
    'topbar.clipBadgeTitle': 'Jump to Clip selection (Ctrl+1)',
    'topbar.loadingClips': 'Loading clips...',
    'topbar.noClipSelected': 'No clip selected',
    'topbar.noClipsFound': 'No clips found',
    'topbar.backendOffline': 'Backend offline',
    'topbar.stageRailAria': 'Study stages',
    'transcription.done': 'Transcribed {percent}%',
    'transcription.priority': 'Next at {time}',
    'transcription.resume': 'Resume transcription',
    'transcription.ready': 'Start practicing “{title}”',
    'transcription.finished': 'Transcription complete',
    'transcription.pinFailed': 'Could not save this version of the segment',
    'progress.complete': 'Segment complete',
    'progress.unavailable': 'Progress unavailable',
    'progress.failed': 'Couldn’t save progress. Reopen the clip and try again.',
    'topbar.theme': 'Theme',
    'theme.system': 'Follow system',
    'theme.dark': 'Dark mode',
    'theme.toDark': 'Switch to dark mode',
    'theme.toLight': 'Switch to light mode',
    'theme.pin': 'Following system. Click to keep the current theme.',
    'topbar.readingSize': 'Reading size',
    'topbar.small': 'Small',
    'topbar.default': 'Default',
    'topbar.large': 'Large',
    'topbar.speedDownTitle': 'Slower (Ctrl+-)',
    'topbar.speedDownAria': 'Decrease speed',
    'topbar.speedPillTitle': 'Playback speed (Ctrl+- / Ctrl+=)',
    'topbar.speedUpTitle': 'Faster (Ctrl+=)',
    'topbar.speedUpAria': 'Increase speed',
    'topbar.localeToggleTitle': 'Switch UI Language: 中文 / English',
    'topbar.localeToggleAria': 'Switch to Chinese UI',
    'topbar.cmdTriggerTitle': 'Open Command Palette (Ctrl+K)',

    // Waveform & Transport
    'waveform.stripAria': 'Audio waveform',
    'waveform.play': 'PLAY',
    'waveform.pause': 'PAUSE',
    'waveform.playTitle': 'Play / Pause (Ctrl+Space) · Replay (Tab)',
    'waveform.prevSegTitle': 'Previous Segment (Alt+Left)',
    'waveform.prevSegAria': 'Previous segment',
    'waveform.nextSegTitle': 'Next Segment (Alt+Right)',
    'waveform.nextSegAria': 'Next segment',

    // Telemetry Bar
    'telemetry.ready': 'READY',
    'telemetry.mode.select': 'SELECT',
    'telemetry.mode.blind': 'BLIND',
    'telemetry.mode.deep': 'DEEP',
    'telemetry.mode.recite': 'RECITE',
    'telemetry.mode.unlocked': 'UNLOCKED',
    'telemetry.mode.peek': 'PEEK L{level}',
    'telemetry.mode.rec': 'REC',
    'telemetry.mode.chorusing': 'CHORUSING',
    'telemetry.hint.startBlind': 'Start Blind',
    'telemetry.hint.select': 'Select',
    'telemetry.hint.commands': 'Commands',
    'telemetry.hint.replay': 'Replay',
    'telemetry.hint.peekL14': 'Hold Peek L1-4',
    'telemetry.hint.unlock': 'Unlock',
    'telemetry.hint.grade': 'Grade',
    'telemetry.hint.seg': 'Seg',
    'telemetry.hint.rewind': '-1.5s',
    'telemetry.hint.recite': 'Recite',
    'telemetry.hint.native': 'Native',
    'telemetry.hint.record': 'Record',
    'telemetry.hint.yours': 'Yours',
    'telemetry.hint.chorus': 'Chorus',
    'telemetry.hint.cues': 'Cues',

    // Stage 1: Select Clip
    'stage1.unreadable': 'Could not open {ids}. Check the local files and reopen Mora.',
    'stage1.clipsHeading': 'Study Library ({count})',
    'library.search': 'Search titles, channels or sources',
    'library.favorites': 'Favorites only',
    'library.favorite': 'Add to favorites',
    'library.unfavorite': 'Remove from favorites',
    'library.noMatch': 'No matches',
    'library.new': 'Not started',
    'library.last': 'Last studied {time}',
    'library.start': 'Start',
    'library.resume': 'Resume',
    'library.details': 'Details',
    'library.title': 'Library title',
    'library.rename': 'Rename',
    'library.original': 'Original title · {title}',
    'stage1.startBlindBtn': 'Start Blind Dictation (Enter)',
    'stage1.noClips': 'Choose “+ Import YouTube” to add your first clip.',
    'stage1.defaultSource': 'Local clip',
    'stage1.trash': 'Trash',
    'stage1.move': 'Move to Trash',
    'stage1.restore': 'Restore',
    'stage1.moved': 'Moved to Trash',
    'stage1.restored': 'Clip restored',
    'stage1.emptyTrash': 'Empty Trash',
    'stage1.confirmEmptyTrash': 'Permanently delete the clips in Trash ({count}) and their dictation drafts? Your Study Notes and their audio will stay available.',
    'stage1.deletePermanently': 'Delete permanently',
    'stage1.emptyTrashFailed': 'Mora couldn’t confirm that Trash is empty. Check which clips remain.',
    'stage1.trashEmpty': 'Trash is empty',
    'stage1.trashSize': 'Clips in Trash use {mb} MiB',
    'stage1.restoreFailed': 'Could not restore the clip. Check its files and try again.',
    'stage1.trashFailed': 'Action failed. Try again.',
    'stage1.trashRefreshFailed': 'Could not refresh the list. Reopen Mora to check your clips.',
    'stage1.segCount': '{count} segs',
    'stage1.spotCount': '{count} spots',
    'stage1.segmentsHeading': 'Segments ({count})',
    'stage1.hidePreview': 'Hide Preview',
    'stage1.previewText': 'Preview Text',
    'range.continuous': 'Continuous practice',
    'range.custom': 'Custom time',
    'range.heading': 'Practice range',
    'range.start': 'Start',
    'range.end': 'End',
    'range.practice': 'Practice range',
    'range.jump': 'Continue from start time',
    'range.empty': 'No speech in this range',
    'range.invalid': 'Enter times like 50:00. The start must precede the end, up to {end}.',
    'stage1.sliceHeading': 'Slice Sub-Clip',
    'stage1.sliceStart': 'Start Seg',
    'stage1.sliceEnd': 'End Seg',
    'stage1.sliceTitleLabel': 'New Clip Title',
    'stage1.sliceTitlePlaceholder': '{title} (Slice)',
    'stage1.sliceSubmit': 'Create Sub-Clip Slice',
    'stage1.slicePending': 'Waiting for this range to be transcribed',
    'stage1.importYoutubeBtn': '+ Import YouTube',
    'stage1.ytPanelTitle': 'Import YouTube',
    'stage1.ytFullHint': 'Full audio and transcript',
    'stage1.ytKeepVideo': 'Also save video (uses more space)',
    'stage1.ytOpenSaved': 'Open for Practice',
    'stage1.ytSaved': 'Already in your library',
    'stage1.ytMissing': 'This video was deleted from your library. Select Probe to import it again.',
    'stage1.ytInTrash': 'This video is in Trash. Restore it to continue practicing.',
    'status.ytSaved': 'Opened “{title}”',
    'stage1.ytCloseTitle': 'Close import panel (Esc)',
    'stage1.ytUrlPlaceholder': 'https://www.youtube.com/watch?v=...',
    'stage1.ytUrlAria': 'YouTube video URL',
    'stage1.ytProbeBtn': 'Probe',
    'stage1.ytProbingBtn': 'Probing...',
    'stage1.ytChaptersHeading': 'Chapters ({count})',
    'stage1.ytKindLabel': 'Kind',
    'stage1.ytTitleLabel': 'Video Title',
    'stage1.ytTitlePlaceholder': 'Enter video title...',
    'stage1.ytImportSubmitBtn': 'Save to Library',
    'stage1.ytImportRetryBtn': 'Retry Import',
    'stage1.ytImportingBtn': 'Importing...',
    'stage1.ytChecking': 'Reconnecting to check import progress…',
    'stage1.ytProgressUnknown': 'Progress unavailable. The import may still be running.',
    'stage1.ytReconnect': 'Check Import Progress',
    'stage1.ytStage.starting': 'Starting import job...',
    'stage1.ytStage.downloading': 'Downloading media...',
    'stage1.ytStage.model': 'First import · Downloading and caching the speech model locally…',
    'stage1.ytStage.transcribing': 'Transcribing audio locally...',
    'stage1.ytStage.segmenting': 'Segmenting transcript...',
    'stage1.ytStage.writing': 'Saving to your library...',
    'stage1.ytStage.ready': 'Local clip ready',
    'stage1.ytStage.failed': 'Import failed',
    'stage1.ytErrEmptyUrl': 'Enter a YouTube video URL',
    'stage1.ytErrInvalidUrl': 'Invalid URL: enter a valid YouTube link (youtube.com / youtu.be)',
    'stage1.ytErrProbeFailed': 'Could not load the video details. {reason}',
    'stage1.ytErrImportFailed': 'Import failed. Your import settings are unchanged. {reason}',
    'stage1.ytFailure.timeout': 'The request timed out. Try again later.',
    'stage1.ytFailure.network': 'Connection lost. Check your network and try again.',
    'stage1.ytFailure.service': 'Service temporarily unavailable. Try again later.',
    'stage1.ytFailure.forbidden': 'YouTube restricted access. Try again later or choose a public video.',
    'stage1.ytFailure.unavailable': 'Video unavailable. Check the link or choose another video.',
    'stage1.ytFailure.too_short': 'Choose a video at least 10 seconds long.',
    'stage1.ytFailure.live': 'Wait for the live stream to end, then try again.',
    'stage1.ytFailure.single_video': 'Open a single video and paste its link.',
    'stage1.ytFailure.interrupted': 'The previous job is no longer available. Choose Retry Import.',
    'stage1.ytFailure.rate_limit': 'Too many requests. Try again later.',
    'stage1.ytFailure.model': 'The speech model is unavailable. Check your network and try again.',
    'stage1.ytFailure.no_speech': 'No speech detected. Choose a video with clear speech.',
    'stage1.ytFailure.conversion': 'Could not process the audio. Try another video.',
    'stage1.ytFailure.storage': 'Could not save files. Check free space and write permissions, then try again.',
    'stage1.ytFailure.busy': 'Another task is running. Try again shortly.',
    'stage1.ytFailure.unknown': 'Try again later or choose another video.',

    // Stage 2: Blind Dictation
    'stage2.badgeBlind': 'BLIND',
    'stage2.badgePeek': 'PEEK L{level}',
    'stage2.badgeUnlocked': 'UNLOCKED',
    'stage2.noSegment': 'NO SEGMENT',
    'stage2.modeCloze': 'Mode: Cloze',
    'stage2.modeFull': 'Mode: Full',
    'stage2.peekHoldBtn': 'Hold Alt Peek',
    'stage2.peekHoldTitle': 'Hold to peek L1 (or Hold Alt on keyboard)',
    'stage2.unlockBtn': 'Unlock (Alt+U)',
    'stage2.hideBtn': 'Hide (Alt+U)',
    'stage2.unlockTitle': 'Soft-gate unlock current segment text (Alt+U)',
    'stage2.emptyPassed': 'PASSED',
    'stage2.emptyGuarded': 'Text hidden',
    'stage2.peekMeta': 'EPHEMERAL PEEK · RELEASE ALT TO HIDE',
    'stage2.inputPlaceholder': 'Type what you hear…',
    'stage2.barReplay': 'replay',
    'stage2.barPeek': '+ H / 1–4 peek',
    'stage2.barGrade': 'grade',
    'stage2.barNext': 'next',
    'stage2.gradeBtn': 'Grade (Enter)',
    'stage2.diffPass': 'PASS{words}{acc}',
    'stage2.diffPassWords': ' · {count} words',
    'stage2.diffIssues': '{count} ISSUE{plural}{acc}',
    'stage2.diffNextBtn': 'Next Segment (Enter)',
    'stage2.showFeedback': 'Show feedback',
    'stage2.hideFeedback': 'Hide feedback',
    'stage2.draftConflict': 'Both tabs edited this draft. Closing this tab now will discard your edits. The other version is below.',
    'stage2.draftCleared': 'The other tab cleared the draft.',
    'stage2.keepDraft': 'Keep this version',
    'stage2.useDraft': 'Use the other version',
    'stage2.diffFailHint': 'Replay with Tab or inspect in Stage 3 (Ctrl+3)',

    // Study Notes
    'storage.settings': 'Settings',
    'storage.title': 'Storage',
    'storage.learning': 'Learning content',
    'storage.model': 'Offline resources · English speech model',
    'storage.cache': 'Temporary cache',
    'storage.trash': 'Trash',
    'storage.external': 'Managed in the desktop app',
    'storage.remove': 'Remove model',
    'storage.clear': 'Clear cache',
    'storage.review': 'View Trash',
    'storage.confirm': 'The next transcription will download the English model again (about 148 MB).',
    'storage.working': 'Checking storage…',
    'storage.done': 'Cleanup complete',
    'storage.busy': 'Wait for the import or video lookup to finish.',
    'storage.failed': 'Some files changed or are in use. Try again later.',
    'storage.unavailable': 'Storage unavailable. Reopen Settings to try again.',
    'notes.title': 'Study Notes',
    'notes.close': 'Close',
    'notes.options': 'Include in note',
    'notes.translation': 'Translation',
    'notes.clearSelection': 'Clear selection “{text}”',
    'notes.example': 'Example',
    'notes.confirmExample': 'Delete this example note?',
    'notes.saveSentence': 'Save sentence',
    'notes.saveSelection': 'Save selection',
    'notes.saveHelp': 'Select text from the sentence or an example, or save the whole sentence (Ctrl+S)',
    'notes.selectWithin': 'Select the exact words in one original sentence or example.',
    'notes.saved': 'Saved to Study Notes',
    'notes.unconfirmed': 'Couldn’t confirm this save. Retry with the same content to avoid a duplicate.',
    'notes.loading': 'Loading study notes…',
    'notes.loadFailed': 'Couldn’t load study notes. Try again.',
    'notes.empty': 'No study notes yet. In Deep Understanding, select an expression to save or save the whole sentence.',
    'notes.play': 'Play audio',
    'notes.pause': 'Pause',
    'notes.audioFailed': 'Couldn’t play the audio. Try again.',
    'notes.comment': 'My comment',
    'notes.status': 'Review status',
    'notes.pending': 'Awaiting review',
    'notes.reviewing': 'Under review',
    'notes.mastered': 'Mastered',
    'notes.update': 'Save changes',
    'notes.updated': 'Changes saved',
    'notes.conflict': 'This comment changed in another window. Compare your draft above with the saved comment below.',
    'notes.currentComment': 'Saved comment',
    'notes.useCurrent': 'Use saved comment',
    'notes.saveMine': 'Replace with my draft',
    'notes.statusConflict': 'Another window changed the review status to “{status}”. Your selection is still shown above.',
    'notes.useCurrentStatus': 'Use saved status',
    'notes.useCurrentBoth': 'Use saved comment and status',
    'notes.saveMyChanges': 'Save my changes',
    'notes.delete': 'Delete',
    'notes.confirm': 'Delete this note and its audio?',
    'notes.deleteNow': 'Confirm deletion',
    'notes.cancel': 'Cancel',
    'notes.finishRecording': 'Finish recording before opening Study Notes.',
    'notes.discard': 'Discard unsaved changes?',
    'notes.discardNow': 'Discard changes',

    // Stage 3: Deep Understanding
    'stage3.selectClipFirst': 'Select a clip first.',
    'dictionary.context': 'In context',
    'dictionary.phrase': 'Phrase senses',
    'dictionary.senses': 'Dictionary senses',
    'dictionary.lemma': 'Base form',
    'dictionary.details': 'More meanings',
    'dictionary.close': 'Close dictionary',
    'dictionary.cambridge': 'Cambridge Dictionary ↗',
    'dictionary.replay': 'Replay segment',
    'dictionary.missing': 'Word not in the offline dictionary.',
    'dictionary.error': 'Could not load the offline dictionary.',
    'dictionary.sources': 'Dictionary sources and licenses',
    'dictionary.sourcesError': 'Could not load sources and licenses.',
    'dictionary.question': 'Ask about this word',
    'stage3.segHeading': 'Segment #{id} · {start} – {end}',
    'stage3.replayBtn': 'Play sentence (Tab)',
    'stage3.playSelection': 'Play selection',
    'questions.translate': 'Translate',
    'questions.translatePrompt': 'Translate this passage in context.',
    'questions.grammar': 'Grammar',
    'questions.grammarPrompt': 'How does this part fit into the sentence?',
    'questions.sound': 'Pronunciation tips',
    'questions.soundPrompt': 'What should I listen for in the linking, reductions and stress?',
    'questions.prompt': 'Select text or ask about the whole sentence',
    'questions.send': 'Ask',
    'questions.waiting': 'Getting an answer…',
    'questions.saveHelp': 'Choose answers under “Include in note”.',
    'questions.failed': 'Couldn’t get an answer. Try again.',
    'questions.changed': 'The lesson or coach settings changed. Reopen this sentence.',
    'questions.show': 'Show translation',
    'questions.hide': 'Hide translation',
    'questions.loading': 'Loading translation…',
    'questions.unavailable': 'No translation yet. Enable AI in Deep Understanding to translate this sentence.',
    'questions.retry': 'Couldn’t get a translation. Try again.',
    'stage3.clipStart': '[START OF CLIP]',
    'stage3.clipEnd': '[END OF CLIP]',
    'stage3.weakFormsHeading': 'Weak Forms & Reductions',
    'stage3.analyzing': 'Analyzing segment...',
    'stage3.coachUnavailable': 'Coach unavailable: {error}',
    'stage3.contractionTag': 'contraction',
    'stage3.noWeakForms': 'No reduced weak forms flagged in this segment.',
    'stage3.notesHeading': 'Structure, Chunks & Cadence',
    'stage3.noExtraNotes': 'No extra structure notes.',
    'stage3.selectSegmentNotes': 'Select a segment to inspect notes.',
    'stage3.blindspotsHeading': 'Blind Spots ({visible}/{total})',
    'stage3.filterSeg': 'Seg ({count})',
    'stage3.filterClip': 'All Clip ({count})',
    'stage3.hideMarkdown': 'Hide blindspots.md',
    'stage3.showMarkdown': 'blindspots.md',
    'stage3.phrasePlaceholder': 'Phrase / word...',
    'stage3.notePlaceholder': 'Chinese / English comprehension note...',
    'stage3.addBtn': 'Add',
    'stage3.emptySegSpots': 'No blind spots recorded for this segment yet.',
    'stage3.emptyClipSpots': 'No blind spots recorded for this clip yet.',
    'stage3.deleteTitle': 'Delete blind spot',
    'stage3.deleteBtn': 'del',

    // Stage 4: Extreme Recitation
    'stage4.cueL0': 'L0 Full',
    'stage4.cueL1': 'L1 Glue Cloze',
    'stage4.cueL2': 'L2 Anchors',
    'stage4.cueL3': 'L3 Blind',
    'stage4.cueTabTitle': 'Recall Cue {label} ({key})',
    'stage4.chorusingOn': 'Chorusing: ON (Alt+C)',
    'stage4.chorusingOff': 'Chorusing Loop (Alt+C)',
    'stage4.chorusingTitle': 'Loop audio with 1.5x proportional speaking gap (Alt+C)',
    'stage4.chorusingListening': 'CHORUSING · LISTEN & SHADOW',
    'stage4.chorusingGapRatio': '1.5x PROPORTIONAL GAP',
    'stage4.chorusingSpeakGap': 'SPEAK GAP · {remain}s / {total}s',
    'stage4.cuesLoading': 'Loading Recall Cues...',
    'stage4.cuesError': 'Cues unavailable: {error}',
    'stage4.cuesEmpty': 'Select a segment to begin recitation.',
    'stage4.l3BlindPrompt': 'BLIND RECALL · SPEAK FROM MEMORY',
    'stage4.l1MaskedBadge': '{count} function-glue blanks masked · recall aloud',
    'stage4.recStart': 'Record (Alt+R)',
    'stage4.recStop': 'Stop Recording (Alt+R)',
    'stage4.recAnalyzing': 'Analyzing...',
    'stage4.playSelf': 'Play Yours (Alt+M)',
    'stage4.playingSelf': 'Playing Yours...',
    'stage4.playNative': 'Play Native (Tab)',
    'stage4.micLabel': 'Microphone',
    'stage4.micDefault': 'System default',
    'stage4.micSaved': 'Saved microphone',
    'stage4.micOffline': 'Saved microphone (offline)',
    'stage4.micLevel': 'Input level',
    'stage4.micActive': 'Using {device}',
    'stage4.micPermission': 'Allow microphone access when you first record to see available devices.',
    'stage4.micIssue.silent': 'No sound to score. Check if you’re muted or try another microphone.',
    'stage4.micIssue.offline': 'The selected microphone is offline. Reconnect it or choose another microphone.',
    'stage4.micIssue.ended': 'Recording stopped unexpectedly. Check your microphone connection and try again.',
    'stage4.envNative': 'Native',
    'stage4.envYours': 'Yours',
    'stage4.fluencyAnalyzing': 'Running acoustic pause & DTW fluency check...',
    'stage4.fluencyIdle': 'Press Alt+R to record your recitation; Rust analyzes pace, stalls, articulation, and rhythm DTW.',
    'stage4.fluencyPass': 'FLUENCY PASS',
    'stage4.fluencyFail': 'FLUENCY FLAGS',
    'stage4.metricPace': 'pace ',
    'stage4.metricArticulation': 'articulation ',
    'stage4.metricArticulationRef': '{hyp}% (ref {ref}%)',
    'stage4.metricDtw': 'DTW ',
    'stage4.metricStalls': 'stalls ',
    'stage4.fluencyClean': 'NO STALLS · NATURAL CADENCE',

    // Command Palette
    'palette.aria': 'Command Palette',
    'palette.placeholder': 'Type a command, stage, clip, or speed (EN / 中文)...',
    'palette.empty': 'No matching commands',
    'palette.activeTag': 'active',
    'palette.group.stage': 'Stage',
    'palette.group.audio': 'Audio',
    'palette.group.nav': 'Nav',
    'palette.group.blind': 'Blind',
    'palette.group.deep': 'Deep',
    'palette.group.recite': 'Recite',
    'palette.group.speed': 'Speed',
    'palette.group.clip': 'Clip',
    'palette.group.lang': 'Lang',
    'palette.cmd.stage1': 'Stage 1: Select Clip',
    'palette.cmd.stage2': 'Stage 2: Blind Dictation',
    'palette.cmd.stage3': 'Stage 3: Deep Understanding',
    'palette.cmd.stage4': 'Stage 4: Extreme Recitation',
    'palette.cmd.replay': 'Replay Current Segment',
    'palette.cmd.playPause': 'Play / Pause',
    'palette.cmd.rewind': 'Rewind 1.5s',
    'palette.cmd.nextSeg': 'Next Segment',
    'palette.cmd.prevSeg': 'Previous Segment',
    'palette.cmd.toggleCloze': 'Toggle Full / Cloze Mode (current: {mode})',
    'palette.cmd.modeFull': 'full',
    'palette.cmd.modeCloze': 'cloze',
    'palette.cmd.unlockText': 'Toggle Unlock Segment Text',
    'palette.cmd.viewMd': 'Inspect Raw blindspots.md',
    'palette.cmd.chorusing': 'Toggle Chorusing Loop Mode',
    'palette.cmd.record': 'Start / Stop Mic Recording',
    'palette.cmd.playSelf': 'Play Self Recording',
    'palette.cmd.toggleLocale': 'Switch Language: 中文 / English',
    'palette.cmd.setSpeed': 'Set Playback Speed {speed}x',
    'palette.cmd.jumpClip': 'Jump Clip: {title}',
    'palette.cmd.importYoutube': 'Import YouTube Video',

    // Status Toasts & Errors
    'status.audioError': 'Audio error: {error}',
    'status.backendFailed': 'Failed to connect to study-host: {error}',
    'status.sessionOnly': 'Local storage is unavailable. Your place, drafts and library preferences will last only for this session.',
    'status.clipLoadFailed': 'Failed to load clip: {error}',
    'status.blindspotsSyncFailed': 'Blind spots sync failed: {error}',
    'status.speedSet': 'Speed {speed}x',
    'status.hintUnavailable': 'Hint unavailable: {error}',
    'status.typeFirst': 'Type what you hear first, or hold Alt to peek',
    'status.gradePass': 'PASS — Press Enter or Ctrl+Enter for next segment',
    'status.gradeIssues': 'Differences in this attempt: {count}. Press Tab to replay.',
    'status.gradeFailed': 'Grading failed: {error}',
    'status.finalSegment': 'Final segment reached — switch to Stage 3 Deep (Ctrl+3)',
    'status.recTooShort': 'Recording too short — hold Alt+R longer while speaking',
    'status.fluencyPass': 'Fluency PASS — Press Alt+M to self-check vs Tab native',
    'status.fluencyFlags': 'Fluency flags: {flags}',
    'status.fluencyFailed': 'Fluency analysis failed: {error}',
    'status.recordingLive': 'Recording. Fluency check starts after 4 minutes. Press Alt+R to finish sooner.',
    'status.micUnavailable': 'Mic unavailable: {error}',
    'status.micPermissionDenied': 'permission denied',
    'status.micApiUnavailable': 'Microphone API unavailable in this environment',
    'status.noRecording': 'No recording yet — press Alt+R to record your recitation',
    'status.sliceCreated': 'Created sub-clip "{title}"',
    'status.sliceFailed': 'Slice failed: {error}',
    'status.enterPhrase': 'Enter a phrase to log as a Blind Spot',
    'status.blindspotSaved': 'Saved Blind Spot "{phrase}"',
    'status.blindspotKept': '“{phrase}” is already saved. Your original note is unchanged.',
    'status.blindspotChanged': 'This blind spot changed elsewhere. Your text is still here. Review it before saving again.',
    'stage3.replaceNote': 'Replace the note for “{phrase}”?\n\nCurrent note\n{previous}\n\nNew note\n{next}',
    'status.saveFailed': 'Save failed: {error}',
    'status.blindspotDeleted': 'Deleted Blind Spot',
    'status.deleteFailed': 'Delete failed: {error}',
    'status.localeSwitched': 'Switched UI to English',
    'status.invalidClip': 'Incomplete clip information',
    'status.ytOpenFailed': 'Saved “{title}”. Select it again to retry opening it.',
    'status.ytRefreshFailed': 'Saved “{title}”. Reopen Mora to refresh the clip list.',
    'status.ytImportDone': 'Imported "{title}"',
    'status.ytImportFailed': 'YouTube import failed: {error}',
  },
};

export function t(key, params = null) {
  const table = MESSAGES[currentLocale] || MESSAGES.zh;
  const raw = table[key] ?? MESSAGES.en[key] ?? key;
  if (!params || typeof raw !== 'string') return raw;
  return raw.replace(/\{([a-zA-Z0-9_]+)\}/g, (_, k) =>
    params[k] !== undefined && params[k] !== null ? String(params[k]) : ''
  );
}

// ============================================================================
// Stage Tab Labels & Hover Titles (Supports ?labelStyle=pure|bilingual)
// ============================================================================
const STAGE_TAB_META = {
  1: { zh: '选片', en: 'Select', title: 'Select Clip · Ctrl+1', shortKey: 'telemetry.mode.select' },
  2: { zh: '盲听', en: 'Blind', title: 'Blind Dictation · Ctrl+2', shortKey: 'telemetry.mode.blind' },
  3: { zh: '精解', en: 'Deep', title: 'Deep Understanding · Ctrl+3', shortKey: 'telemetry.mode.deep' },
  4: { zh: '背诵', en: 'Recite', title: 'Extreme Recitation · Ctrl+4', shortKey: 'telemetry.mode.recite' },
};

export function getStageTabParts(stageNum) {
  const meta = STAGE_TAB_META[stageNum] || STAGE_TAB_META[1];
  if (currentLocale === 'en') {
    return { primary: meta.en, secondary: '', title: meta.title };
  }
  return {
    primary: meta.zh,
    secondary: currentLabelStyle === 'bilingual' ? meta.en : '',
    title: meta.title,
  };
}

export function getStageShortMode(stageNum) {
  const meta = STAGE_TAB_META[stageNum] || STAGE_TAB_META[1];
  return t(meta.shortKey);
}

// ============================================================================
// Domain Enum & Badge Translators (GLOSSARY.md Aligned)
// ============================================================================
const BLINDSPOT_KIND_DEFS = [
  { value: 'weak_form', zh: '弱读 Weak Form', zhSelect: '弱读 (Weak Form)', en: 'Weak Form' },
  { value: 'vocabulary', zh: '生词习语', zhSelect: '生词习语', en: 'Vocabulary' },
  { value: 'inflection', zh: '词尾屈折', zhSelect: '词尾屈折', en: 'Inflection' },
  { value: 'homophone', zh: '同音近音', zhSelect: '同音近音', en: 'Homophone' },
  { value: 'pragmatic', zh: '语用表达', zhSelect: '语用表达', en: 'Pragmatic' },
];

export function getBlindspotKindOptions() {
  return BLINDSPOT_KIND_DEFS.map((d) => ({
    value: d.value,
    label: currentLocale === 'zh' ? d.zhSelect : d.en,
  }));
}

export function translateBlindspotKind(rawKind) {
  const norm = String(rawKind || '')
    .replace(/([a-z])([A-Z])/g, '$1_$2')
    .replace(/-/g, '_')
    .toLowerCase();
  const found = BLINDSPOT_KIND_DEFS.find((d) => d.value === norm);
  if (found) return currentLocale === 'zh' ? found.zh : found.en;
  return norm ? norm.replace(/_/g, ' ') : currentLocale === 'zh' ? '盲点' : 'blind spot';
}

export function translateDiffTier(rawTier) {
  const norm = String(rawTier || '')
    .replace(/([a-z])([A-Z])/g, '$1_$2')
    .toLowerCase();
  const isZh = currentLocale === 'zh';
  if (norm.includes('equivalent')) return { color: 'green', label: isZh ? '等价通过' : 'EQUIVALENT' };
  if (norm.includes('inflection')) return { color: 'amber', label: isZh ? '词尾偏差' : 'INFLECTION' };
  if (norm.includes('homophone') || norm.includes('phonetic')) {
    return { color: 'amber', label: isZh ? '同音混淆' : 'HOMOPHONE' };
  }
  if (norm.includes('weak')) return { color: 'orange', label: isZh ? '弱读漏听' : 'WEAK FORM' };
  if (norm.includes('extra')) return { color: 'red', label: isZh ? '多写词' : 'EXTRA' };
  return { color: 'red', label: isZh ? '用词偏差' : 'WORD MISMATCH' };
}

export function translateClipKind(rawKind) {
  const norm = String(rawKind || '').trim().toLowerCase();
  if (currentLocale !== 'zh') return rawKind || '';
  const map = {
    interview: '访谈',
    news: '新闻',
    podcast: '播客',
    speech: '演讲',
    dialogue: '对话',
    lecture: '讲座',
  };
  return map[norm] || rawKind || '';
}

export function translateImportError({ key, code }) {
  if (code === undefined) return t(key);
  const reason = `stage1.ytFailure.${code}`;
  return t(key, { reason: t(Object.hasOwn(MESSAGES.en, reason) ? reason : 'stage1.ytFailure.unknown') });
}

export function translateImportStage(rawStage) {
  const norm = String(rawStage || 'starting').trim().toLowerCase();
  const key = `stage1.ytStage.${norm}`;
  const table = MESSAGES[currentLocale] || MESSAGES.zh;
  if (table[key]) return table[key];
  if (MESSAGES.en[key]) return MESSAGES.en[key];
  return norm;
}

export function translateCoachProvider(rawProvider) {
  const p = String(rawProvider || '').trim();
  if (!p) return '';
  if (currentLocale === 'zh' && p === 'offline-heuristic') {
    return '本地启发式教练';
  }
  return p;
}

export function translateAcceptedNote(raw) {
  const s = String(raw || '');
  const isZh = currentLocale === 'zh';
  if (s === 'contraction_or_format_equivalent') {
    return isZh ? '缩读 / 格式等价' : 'contraction / format ok';
  }
  if (s.startsWith('proper_noun:')) {
    const detail = s.slice('proper_noun:'.length);
    return isZh ? `专有名词放行 (${detail})` : `proper noun ok (${detail})`;
  }
  if (s === 'stutter_cleaned' || s.toLowerCase().includes('stutter')) {
    return isZh ? '已滤除口误重复' : 'stutter cleaned';
  }
  return s.replace(/_/g, ' ');
}

export function translateAutoBlindspotNote(rawNote) {
  const s = String(rawNote || '');
  if (!s || currentLocale !== 'zh') return s;

  let m = s.match(/^Omitted unstressed weak form '([^']+)' in blind dictation\.$/);
  if (m) return `盲听听写漏听了弱读功能词 “${m[1]}”。`;

  m = s.match(/^Heard '([^']+)' instead of inflected form '([^']+)'\.$/);
  if (m) return `词尾屈折听辨偏差：听成 “${m[1]}”，原文为 “${m[2]}”。`;

  m = s.match(/^Confused homophone\/phonetic pair: wrote '([^']+)' for '([^']+)'\.$/);
  if (m) return `同音/近音混淆：写成 “${m[1]}”，原文为 “${m[2]}”。`;

  m = s.match(/^Missed content word '([^']+)' in blind dictation\.$/);
  if (m) return `盲听听写漏听了实词 “${m[1]}”。`;

  m = s.match(/^Wrote '([^']+)' instead of '([^']+)' in blind dictation\.$/);
  if (m) return `盲听听写偏差：写成 “${m[1]}”，原文为 “${m[2]}”。`;

  return s;
}

// ============================================================================
// Structured Backend Diagnostic Dictionaries (Stage 3 Coach & Stage 4 Fluency)
// Covers all structured codes + graceful fallback for pre-structured responses
// ============================================================================
const COACH_NOTE_CODES = {
  // Weak forms (19 codes)
  wf_a: {
    zh: '弱读为央元音 /ə/，紧密连读到后面的名词上。',
    en: 'Reduced to schwa /ə/ and linked tightly onto the next noun.',
  },
  wf_an: {
    zh: '在元音开头词前弱读为 /ən/。',
    en: 'Reduced to /ən/ before vowel-initial words.',
  },
  wf_the: {
    zh: '辅音前弱读为 /ðə/，元音前弱读为 /ði/。',
    en: 'Reduced to /ðə/ before consonants or /ði/ before vowels.',
  },
  wf_of: {
    zh: '快速连读中常弱化为 /əv/ 甚至 /ə/（如 out of、kind of）。',
    en: "Often weakened to /əv/ or /ə/ in fast clusters (e.g. 'out of', 'kind of').",
  },
  wf_to: {
    zh: '辅音前弱读为 /tə/，常与相邻动词融在一起。',
    en: 'Reduced to /tə/ before consonants; blends into adjacent verbs.',
  },
  wf_for: {
    zh: '非重读位置弱读为 /fər/。',
    en: 'Reduced to /fər/ in unstressed position.',
  },
  wf_and: {
    zh: '常弱读为 /ən/ 或成音节 /n/，尾音 /d/ 几乎省略。',
    en: 'Frequently reduced to /ən/ or syllabic /n/.',
  },
  wf_that: {
    zh: '作连词或关系代词时弱读为 /ðət/，尾音 /t/ 常不爆破。',
    en: 'As a conjunction/relative pronoun, weakens to /ðət/ with unreleased /t/.',
  },
  wf_at: {
    zh: '弱读为 /ət/，尾音 /t/ 常闪音化或不爆破。',
    en: 'Weakens to /ət/ with flapped or unreleased /t/.',
  },
  wf_from: {
    zh: '连读语流中弱读为 /frəm/。',
    en: 'Weakens to /frəm/ in connected speech.',
  },
  wf_her: {
    zh: '连读中词首 /h/ 常脱落，读作 /ər/。',
    en: 'Initial /h/ often drops in connected speech (/ər/).',
  },
  wf_his: {
    zh: '短语内部词首 /h/ 常脱落，读作 /ɪz/。',
    en: 'Initial /h/ often drops inside phrases (/ɪz/).',
  },
  wf_have: {
    zh: '作助动词时弱读为 /əv/ 或 /v/。',
    en: 'As an auxiliary, reduces to /əv/ or /v/.',
  },
  wf_has: {
    zh: '作助动词时弱读为 /əz/ 或 /z/。',
    en: 'As an auxiliary, reduces to /əz/ or /z/.',
  },
  wf_was: {
    zh: '非重读时弱读为 /wəz/。',
    en: 'Weakens to /wəz/ when unstressed.',
  },
  wf_were: {
    zh: '非重读时弱读为 /wər/。',
    en: 'Weakens to /wər/ when unstressed.',
  },
  wf_are: {
    zh: '在代词与名词后弱读为 /ər/。',
    en: 'Weakens to /ər/ after pronouns and nouns.',
  },
  wf_prep_conj: {
    zh: '非重读介词/连词，语速很快且元音时长明显压缩。',
    en: 'Unstressed preposition/conjunction; spoken quickly with reduced vowel duration.',
  },
  wf_generic: {
    zh: '非重读功能词，在连读语流中快速弱化带过。',
    en: 'Unstressed function word reduced rapidly in connected speech.',
  },

  // CHUNK_LEXICON codes from crates/study-core/src/cues.rs
  chunk_for_having_me: {
    zh: '访谈客套开场语，意为“感谢邀请我来节目做客”。',
    en: "Standard interview courtesy opener meaning 'thank you for inviting me on the show'.",
  },
  chunk_running_late: {
    zh: '表示时间赶不上了，快要迟到。',
    en: 'To be running late means to be behind schedule.',
  },
  chunk_keep_it_together: {
    zh: '习语：在压力或窘迫中稳住情绪、保持镇定。',
    en: 'Idiom: maintain emotional composure under pressure or humiliation.',
  },
  chunk_out_of_corner_of_eye: {
    zh: '习语：用眼角余光瞥见，不必转头直视。',
    en: 'Idiom: notice something peripherally without turning your head directly toward it.',
  },
  chunk_out_of_the_corner_of_your_eye: {
    zh: '习语：用眼角余光瞥见，不必转头直视。',
    en: 'Idiom: notice something peripherally without turning your head directly toward it.',
  },
  chunk_throw_you_off: {
    zh: '动词短语：打乱专注力、节奏或心态，使人分神。',
    en: "Phrasal verb: disrupt someone's focus, rhythm, or composure.",
  },
  chunk_taken_aback: {
    zh: '习语：因意外的态度或事件而大吃一惊、措手不及。',
    en: 'Idiom: startled or surprised by an unexpected attitude or event.',
  },
  chunk_getting_in_her_own_way: {
    zh: '习语：尽管颇有才华，却因自身习惯或反应自我掣肘。',
    en: 'Idiom: self-sabotaging through habits or reactions despite high talent.',
  },
  chunk_in_her_own_way: {
    zh: '习语：阻碍自己的进展，给自己拖后腿。',
    en: "Idiom: undermining one's own progress.",
  },
  chunk_picking_up: {
    zh: '动词短语：拿起某物（也可指察觉信号或习得某种习惯）。',
    en: 'Phrasal verb: lifting an object (or noticing/acquiring a habit or signal).',
  },
  chunk_take_part_in: {
    zh: '固定搭配：正式参加某项活动、听证会或事务。',
    en: 'Collocation: formally participate in an event, hearing, or activity.',
  },
  chunk_fast_tracked: {
    zh: '新闻动词：走快速通道，绕过常规审批流程加速推进。',
    en: 'News verb: accelerated through normal approval or administrative stages.',
  },
  chunk_under_discussion: {
    zh: '正式新闻表达：正在磋商、讨论或审议中。',
    en: 'Formal news phrase: currently being negotiated or considered.',
  },
  chunk_more_than_a_decade: {
    zh: '时间表达：超过十年之久。',
    en: 'Time expression: longer than ten years.',
  },
  chunk_false_statements: {
    zh: '法律/新闻搭配：在官方记录或申请材料中作出的不实陈述。',
    en: 'Legal/news collocation: inaccurate claims made on an official record or application.',
  },
  chunk_deliberate_wrongdoing: {
    zh: '法律/新闻短语：蓄意不当行为，常与“无心之失”相对。',
    en: 'Legal/news phrase: intentional misconduct, contrasted with an innocent mistake.',
  },
  chunk_innocent_mistake: {
    zh: '语用表达：无欺骗意图的无心之失。',
    en: 'Pragmatic framing: an unintentional error without intent to deceive.',
  },
  chunk_faced_with: {
    zh: '固定搭配：面临困境、压力或现实掣肘。',
    en: 'Collocation: confronting a difficult situation or constraint.',
  },
  chunk_in_the_opposite_direction: {
    zh: '固定搭配：朝相反方向推进，与要求或预期背道而驰。',
    en: 'Collocation: moving contrary to what was requested or expected.',
  },
  chunk_stubborn_inflation: {
    zh: '财经搭配：顽固通胀，指物价持续上涨、难以回落。',
    en: 'Economics collocation: persistent price growth that resists cooling down.',
  },
  chunk_high_pressure: {
    zh: '固定搭配：高压态势，带有强烈紧迫感或政治/舆论施压。',
    en: 'Collocation: intense urgency or political/public leverage.',
  },
  chunk_trade_deal: {
    zh: '新闻搭配：贸易协议，指双边或多边关税与商贸协定。',
    en: 'News collocation: bilateral or multilateral tariff and commerce agreement.',
  },
  chunk_lucky_enough: {
    zh: '口语语用：表达“还算幸运”，用于缓和与更糟经历的对比。',
    en: 'Conversational framing softening a contrast with worse experiences.',
  },
  chunk_vulnerable_space: {
    zh: '情感/创作表达：让人感到脆弱、容易暴露在评判之下的处境。',
    en: 'Emotional/creative idiom: a setting where one feels exposed to judgment.',
  },
  chunk_hyper_aware: {
    zh: '固定搭配：高度警觉，对细微社交或环境信号极其敏感。',
    en: 'Collocation: acutely sensitive to tiny social or environmental cues.',
  },
  chunk_kind_of: {
    zh: '缓和语气话语标记，口语中常弱读为 /kaɪndə/（“kinda”）。',
    en: "Hedging discourse marker; commonly reduced to /kaɪndə/ ('kinda') in speech.",
  },
  chunk_sort_of: {
    zh: '缓和语气话语标记，口语中常弱读为 /sɔːrtə/（“sorta”）。',
    en: "Hedging discourse marker; commonly reduced to /sɔːrtə/ ('sorta') in speech.",
  },
  chunk_sorts_of: {
    zh: '复数量词搭配（如 those sorts of things），其中 of 弱读为 /əv/。',
    en: "Plural quantifier phrase ('those sorts of things'); 'of' reduces to /əv/.",
  },
  chunk_you_know: {
    zh: '口语缓冲填充词，用于争取构思时间并拉近共识。',
    en: 'Conversational filler buying planning time and signaling shared context.',
  },
  chunk_i_mean: {
    zh: '口语话语标记，引出进一步澄清或个人视角说明。',
    en: 'Conversational discourse marker introducing clarification or personal framing.',
  },
  chunk_so_far: {
    zh: '时间副词短语：到目前为止。',
    en: "Time adverbial meaning 'up to the present moment'.",
  },
  chunk_right_after: {
    zh: '固定搭配：紧接在某事之后。',
    en: 'Collocation: immediately following an event.',
  },
  chunk_even_if: {
    zh: '让步连词：即使、哪怕，引出不改变结果的假设条件。',
    en: 'Concessive linker introducing a hypothetical condition that does not change the outcome.',
  },
  chunk_out_of: {
    zh: '自然口语中常弱读连读为 /aʊtə/ 或 /aʊɾə/（“outta”）。',
    en: "Frequently reduced to /aʊtə/ or /aʊɾə/ ('outta') in natural speech.",
  },
  chunk_piece_of_paper: {
    zh: '连读词组，夹在 piece 与 paper 中间的 of 常弱化为 /ə/。',
    en: "Connected-speech cluster where 'of' weakens to /ə/ between 'piece' and 'paper'.",
  },
  chunk_come_in: {
    zh: '动词短语：走进房间，或在语境中指“介入/发挥作用”。',
    en: 'Phrasal verb: enter a room or become relevant.',
  },
  chunk_came_in: {
    zh: '动词短语（过去式）：走进来、抵达或传进来。',
    en: 'Phrasal verb (past): entered a room or arrived.',
  },
};

const WF_DIRECT_WORDS = new Set([
  'a', 'an', 'the', 'of', 'to', 'for', 'and', 'that', 'at', 'from',
  'her', 'his', 'have', 'has', 'was', 'were', 'are',
]);
const WF_PREP_CONJ_WORDS = new Set(['in', 'on', 'by', 'with', 'as', 'or', 'but', 'if']);

function inferWeakFormCode(word) {
  const w = String(word || '').trim().toLowerCase();
  if (WF_DIRECT_WORDS.has(w)) return `wf_${w}`;
  if (WF_PREP_CONJ_WORDS.has(w)) return 'wf_prep_conj';
  return 'wf_generic';
}

function normalizePhraseSlug(phrase) {
  return String(phrase || '')
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '');
}

function renderCoachCode(code, args = []) {
  if (!code) return null;
  const isZh = currentLocale === 'zh';
  if (code === 'contraction') {
    const expanded = args[0] || '';
    if (isZh) {
      return expanded
        ? `口语缩读（原形 “${expanded}”），在自然语流中快速滑过仅占一个轻拍。`
        : '口语缩读，在自然语流中快速滑过仅占一个轻拍。';
    }
    return expanded
      ? `Spoken contraction for '${expanded}'; glides quickly as one rhythmic beat.`
      : 'Spoken contraction; glides quickly as one rhythmic beat.';
  }
  const entry = COACH_NOTE_CODES[code];
  if (entry) return isZh ? entry.zh : entry.en;
  return null;
}

export function translateCoachNote(note, fallbackPhrase = '') {
  if (!note) return '';
  if (typeof note === 'string') {
    const wfCode = inferWeakFormCode(note);
    return renderCoachCode(wfCode) || '';
  }

  // 1. Primary path: backend structured code + args
  const code = note.code || '';
  const args = Array.isArray(note.args) ? note.args : [];
  const direct = renderCoachCode(code, args);
  if (direct) return direct;

  // 2. Fallback path for older responses lacking `code`
  const explanation = String(note.explanation || note.note || note.detail || note.reason || '');
  const phrase = String(note.phrase || note.token || note.word || note.surface || fallbackPhrase || '');

  const contractionMatch = explanation.match(/^Spoken contraction for '([^']+)';/i);
  if (contractionMatch) {
    return renderCoachCode('contraction', [contractionMatch[1]]) || explanation;
  }

  const slug = normalizePhraseSlug(phrase);
  if (slug) {
    const chunkTranslated = renderCoachCode(`chunk_${slug}`);
    if (chunkTranslated) return chunkTranslated;
  }

  const lowerPhrase = phrase.trim().toLowerCase();
  if (WF_DIRECT_WORDS.has(lowerPhrase) || WF_PREP_CONJ_WORDS.has(lowerPhrase)) {
    return renderCoachCode(inferWeakFormCode(lowerPhrase)) || explanation;
  }

  return explanation || renderCoachCode('wf_generic') || '';
}

export function translateWeakFormFallback(word) {
  return renderCoachCode(inferWeakFormCode(word)) || '';
}

function renderCadenceCode(code, args = []) {
  const isZh = currentLocale === 'zh';
  switch (code) {
    case 'pace_fast':
      return isZh
        ? `语速偏快（约 ${args[0] ?? ''} WPM）：建议在阶段 4 齐声跟读时先从 0.85x 起步，稳住节奏后再提回 1.0x。`
        : `Fast delivery (~${args[0] ?? ''} WPM): start Stage 4 chorusing at 0.85x before pushing back to 1.0x.`;
    case 'pace_natural':
      return isZh
        ? `自然母语语速（约 ${args[0] ?? ''} WPM）：功能词轻带而过，把重音稳稳落在实词音节上。`
        : `Natural native pace (~${args[0] ?? ''} WPM): keep function words light and land stress cleanly on content syllables.`;
    case 'pace_measured':
      return isZh
        ? `平稳意群语速（约 ${args[0] ?? ''} WPM）：保持词间顺滑连读，避免人为切碎停顿。`
        : `Measured breath-group (~${args[0] ?? ''} WPM): hold smooth linking across words without inserting artificial stops.`;
    case 'weak_form_density':
      return isZh
        ? `弱读密度较高（共 ${args[0] ?? ''} 处，如 ${args[1] ?? ''}）：吞弱非重读元音，切勿按字典重读逐词发音。`
        : `High weak-form density (${args[0] ?? ''} items, e.g. ${args[1] ?? ''}): swallow unstressed vowels instead of pronouncing dictionary forms.`;
    case 'comma_pivot':
      return isZh
        ? '把逗号当作短暂的音高重置转折点，不要停成彻底的静默断气。'
        : 'Use commas as brief pitch-reset pivots rather than full dead-air pauses.';
    default:
      return null;
  }
}

function parseLegacyCadenceTip(tip) {
  const s = String(tip || '').trim();
  if (!s) return '';
  let m = s.match(/^Fast delivery \(~(\d+) WPM\)/i);
  if (m) return renderCadenceCode('pace_fast', [m[1]]) || s;
  m = s.match(/^Natural native pace \(~(\d+) WPM\)/i);
  if (m) return renderCadenceCode('pace_natural', [m[1]]) || s;
  m = s.match(/^Measured breath-group \(~(\d+) WPM\)/i);
  if (m) return renderCadenceCode('pace_measured', [m[1]]) || s;
  m = s.match(/^High weak-form density \((\d+) items,\s*e\.g\.\s*([^)]+)\)/i);
  if (m) return renderCadenceCode('weak_form_density', [m[1], m[2]]) || s;
  if (/^Use commas as brief pitch-reset pivots/i.test(s)) {
    return renderCadenceCode('comma_pivot', []) || s;
  }
  return s;
}

export function translateCadenceItems(coachData) {
  if (!coachData) return [];
  if (Array.isArray(coachData.cadence_items) && coachData.cadence_items.length > 0) {
    return coachData.cadence_items
      .map((item) => {
        if (!item) return '';
        if (typeof item === 'string') return parseLegacyCadenceTip(item);
        const args = Array.isArray(item.args) ? item.args : [];
        return (
          renderCadenceCode(item.code, args) ||
          item.text ||
          item.explanation ||
          ''
        );
      })
      .filter(Boolean);
  }
  if (Array.isArray(coachData.cadence_tips)) {
    return coachData.cadence_tips.map(parseLegacyCadenceTip).filter(Boolean);
  }
  return [];
}

function renderFluencyFlagCode(code, args = []) {
  const isZh = currentLocale === 'zh';
  switch (code) {
    case 'empty_recording':
      return {
        text: isZh ? '录音为空' : 'Empty recording',
        severity: 'red',
      };
    case 'silent_recording':
      return {
        text: isZh ? '未检测到有效发声' : 'No voice detected',
        severity: 'red',
      };
    case 'hesitation_stall':
      return {
        text: isZh ? `句中卡顿停顿 (+${args[0] ?? '1'} 处)` : `Hesitation stall (+${args[0] ?? '1'})`,
        severity: 'red',
      };
    case 'choppy_delivery':
      return {
        text: isZh ? `逐词割裂 (+${args[0] ?? '0'} 处微停顿)` : `Choppy delivery (+${args[0] ?? '0'} pauses)`,
        severity: 'red',
      };
    case 'pace_deviation':
      return {
        text: isZh ? `语速偏差 (${args[0] ?? ''}x)` : `Pace deviation (${args[0] ?? ''}x)`,
        severity: 'amber',
      };
    case 'rhythm_drift':
      return {
        text: isZh ? `节奏包络偏离 (DTW ${args[0] ?? ''})` : `Rhythm drift (DTW ${args[0] ?? ''})`,
        severity: 'amber',
      };
    default:
      return null;
  }
}

function parseLegacyFluencyFlag(rawFlag) {
  const s = String(rawFlag || '').trim();
  if (!s) return null;
  if (s === 'EMPTY_RECORDING') return renderFluencyFlagCode('empty_recording', []);
  if (s === 'SILENT_RECORDING') return renderFluencyFlagCode('silent_recording', []);
  let m = s.match(/^HESITATION_STALL\(\+?(\d+)\)$/);
  if (m) return renderFluencyFlagCode('hesitation_stall', [m[1]]);
  m = s.match(/^CHOPPY_DELIVERY\(\+?(\d+)\s*pauses?\)$/);
  if (m) return renderFluencyFlagCode('choppy_delivery', [m[1]]);
  m = s.match(/^PACE_DEVIATION\(([0-9.]+)x\)$/);
  if (m) return renderFluencyFlagCode('pace_deviation', [m[1]]);
  m = s.match(/^RHYTHM_DRIFT\(([0-9.]+)\)$/);
  if (m) return renderFluencyFlagCode('rhythm_drift', [m[1]]);

  const severity =
    s.startsWith('HESITATION_STALL') || s.startsWith('CHOPPY_DELIVERY') ? 'red' : 'amber';
  return { text: s, severity };
}

export function translateFluencyFlags(report) {
  if (!report) return [];
  if (Array.isArray(report.structured_flags) && report.structured_flags.length > 0) {
    return report.structured_flags
      .map((item) => {
        if (!item) return null;
        if (typeof item === 'string') return parseLegacyFluencyFlag(item);
        const args = Array.isArray(item.args) ? item.args : [];
        return (
          renderFluencyFlagCode(item.code, args) ||
          parseLegacyFluencyFlag(item.text || item.raw || item.label || item.code)
        );
      })
      .filter(Boolean);
  }
  if (Array.isArray(report.flags)) {
    return report.flags.map(parseLegacyFluencyFlag).filter(Boolean);
  }
  return [];
}
