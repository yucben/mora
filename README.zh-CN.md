# Mora

[English](README.md) · [安装 Windows 预览版](#安装-windows-预览版) · [已安装，直接练第一句](#练第一句)

用喜欢的 YouTube 英语访谈练听写。你听一句、写一句，Mora 标出漏听的词。练熟了，再录下自己读的这一句，和原声比一比。

## 安装 Windows 预览版

预览版适用于 Windows 10 和 11（x64），尚未签名。把下面这段话复制给能操作你电脑的 Agent。

```text
请帮我安装并打开 Mora 的 Windows x64 预览版，保留已有学习数据。
在 https://github.com/yucben/mora/actions/workflows/windows.yml
找到 main 分支最近一次成功的构建，下载并解压 Mora-windows-x64。
用随附的 .sha256 校验安装包，匹配后再安装。
遇到 GitHub 登录或 Windows 安全提示时，请让我自己处理。
```

<details>
<summary>手动下载安装</summary>

1. 登录 GitHub，打开 [Windows 构建列表](https://github.com/yucben/mora/actions/workflows/windows.yml?query=branch%3Amain)。点最近一条带绿色对勾的记录，在页面下方的 **Artifacts** 里下载 **Mora-windows-x64**，解压 ZIP。
2. [核对来源和 SHA-256](docs/windows.md#build) 后，双击 `Mora_*_x64-setup.exe`。如果缺少 WebView2，安装程序会联网补齐。装好后，从开始菜单打开 **Mora**。

</details>

Mora 无需注册，安装包自带转写工具。首次导入会联网下载约 148 MB 的英语语音模型。

## 练第一句

1. **导入视频。** 选一段你有权使用的英语视频，最好只有一位说话人，声音清晰。点 **+ 导入 YouTube**，粘贴链接，点 **解析视频**。看到视频标题后，点 **保存到学习库**。
2. **听写。** 第一批句子出来后，点 **开始盲听听写**。原文会隐藏，第一句自动播放。按 `Tab` 重听，写下听到的英文，按 `Enter` 批改。
3. **找出漏听的词。** 下图里的 `+for` 表示漏写了 *for*。按 `Tab` 再听一遍，留意 *Thanks* 和 *meeting* 之间的轻轻带过的 *for*。补上 *for*，再按 `Enter` 批改。
4. **记下进度。** 练完后，勾选播放器上方的 **本句完成**，再按 `Alt+→` 切到下一句。按 `Tab` 播放。

<details>
<summary>找不到「保存到学习库」？展开看导入界面</summary>

解析成功后，保存按钮在视频标题的右下方。默认保存完整音频和转写，勾选 **同时保存视频** 会额外保存一份 MP4。

![导入示例。链接右侧是「解析视频」，下方是视频标题和「保存到学习库」按钮](docs/mora-import-zh.png)

</details>

![听写示例。输入 Thanks meeting me at the harbor studio. 后，Mora 在 Thanks 和 meeting 之间标出漏听的 for，得分为 88%](docs/mora-dictation-zh.png)

## 同一句还能怎么练

- **听不清时看提示。** 在「盲听」里按住 `Alt`，连按 `H` 逐步增加提示。松开 `Alt`，提示就会消失。按 `Alt+U` 查看或隐藏完整原句。
- **查词、记笔记。** 点 **精解**（`Ctrl+3`），点英文单词看音标和中文释义。选中想记的词组按 `Ctrl+S`，也可以直接按 `Ctrl+S` 保存整句。以后在顶栏打开 **学习笔记** 就能重听原声。
- **录音对比。** 点 **背诵**（`Ctrl+4`），按 `Alt+R` 开始录音，首次使用时允许访问麦克风。说完再按一次停止。按 `Alt+M` 听自己的录音，再点 **播放原声**，比较停顿和重音。

## 下次接着练

按 `Ctrl+1` 回到 **选片**，找到视频，点 **继续学习** 回到上次的句子和阶段。已保存的内容可以离线练习。盲听、精解和背诵分别记录进度。

### 导入和选段

在链接框按 `Enter` 解析视频，确认标题和选项后再按一次即可保存。刷新页面后，Mora 会尝试找回当前学习库的导入任务。若进度暂时不可用，点 **重新检查导入进度**。确认任务已中断后，再点 **重试导入**。

下载短暂中断时，Mora 会自动重试。对于支持续传的分片视频，Mora 会复用最近 7 天内缓存且校验通过的部分。视频版本或下载选项改变时，Mora 会重新下载。清理临时缓存也会移除续传数据。

Mora 在本机用 CPU 转写音频。第一批句子就绪后，剩下的内容会在后台继续转写。首次下载模型中断时，检查能否访问 Hugging Face，恢复网络后点 **重试导入**。再次解析同一视频的链接（包括带时间戳的链接）时，可以直接打开已保存的内容。视频在回收站里时，先恢复再练习。

在「练习范围」里选章节，或输入起止时间。想从第 50 分钟开始，填入起点 `50:00`，点「从起点连续学」。如果那里还没有原文，Mora 会在当前批次完成后优先转写那一段。各范围分别保留位置和草稿。

### 学习库和进度

按标题、频道或来源搜索学习库。点星标收藏片段，再用「只看收藏」筛选。展开「详情」可以重命名。

取消勾选「本句完成」即可撤销标记。同一原片切出的片段有重叠时，共用相同句段的标记，每个阶段只计一次。备份学习库时，请一并保存 `clips/.mora-progress-v1.json`。

下次用同一浏览器或桌面应用打开这个学习库时，Mora 会回到上次的片段、句段和阶段。听写草稿、收藏和自定义标题保存在当前浏览器或桌面应用的本地存储里。清除站点数据、切换网址或移动学习库目录会影响恢复。重开时原文提示会收起，录音需要手动开始。

如果两个标签页同时改了同一份听写草稿，请在关闭页面前对照两个版本，选择要保留的内容。你也可以先把另一页的内容复制到输入框，再选 **保留本页版本**。

## 查词、精解和学习笔记

在 **精解** 中，点英文单词即可离线查词。词典收录的词会显示原形、音标和释义。点 **查剑桥词典 ↗** 在浏览器中打开英汉双语词条。链接只包含查询词。点 **听原句** 可重播原声。选中带有明确时间的词组，就能重听这段原声。

如需 AI 讲解，打开「设置」里的「AI 精解设置」，选择讲解语言，填写兼容网关的地址、模型和密钥，勾选「本次启用 AI 精解」。启用后进入精解，Mora 会把当前句和后两句连同相邻文字发给网关。选中英文可翻译、问语法或继续追问。追问会附上选文、讲解和相关对话。点「生成整片精解」才会处理全片。

盲听和背诵时，点「显示译文」可查看本句译文，10 秒后自动收起。若本机没有译文且已启用 AI，Mora 会向网关请求本句精解。网关可能收费。停用 AI 并保存设置、退出桌面应用或停止本地服务后，Mora 会清除密钥，已保存的讲解仍可离线阅读。

保存笔记时，在「笔记内容」里勾选想留下的译文、讲解和回答。原句笔记会保存来源、位置和原声。AI 例句只保存文字。

在评论框里也能按 `Ctrl+S` 保存。如果弱读词在原句里出现了好几次，请在原句中选中想记的那一次。如果看到保存结果未确认的提示，保留内容，在同一标签页再次保存。确认成功后再保存，会另建一条笔记。

从顶栏打开「学习笔记」，就能重听原声、写下自己的理解，或把复习状态改为「复习中」或「已掌握」。原片段移走后，仍可离线查看和播放。确认删除单条笔记时，对应的原声副本也会删除。

## 跟读和背诵

按 `Ctrl+4` 进入背诵，按 `Alt+C` 开启齐声跟读。熟悉后，用 `Alt+0` 到 `Alt+3` 逐步减少提示，从看全文、遮住弱读词、只看关键词，练到完全脱稿。

如果音量条一直不动，停止录音，在背诵区选中正在使用的麦克风，再录一次。Mora 会记住你的选择，系统默认输入保持不变。麦克风离线时，重新连接或选择其他设备。静音录音会跳过流利度评分。

## 常用操作

Mora 默认**跟随系统**。点顶栏的月亮切到深色，点太阳切回浅色。点旁边的显示器图标可恢复跟随系统，再点一次可固定当前主题。Mora 会在这台设备上记住选择。切换主题时，音频会继续播放，听写草稿也会保留。

顶栏的 **Aa** 提供小号、标准和大号三档字号。调整字号时会保留听写草稿，浏览器会记住字号偏好。点击 **中 / EN** 可以切换界面语言。

| 操作 | 快捷键 |
| --- | --- |
| 打开命令面板，用中文或英文搜索操作 | `Ctrl+K` |
| 依次切换到选片、盲听、精解、背诵 | `Ctrl+1` 至 `Ctrl+4` |
| 播放或暂停 | `Ctrl+Space` |
| 听写时重播当前句 | `Tab` |
| 上一句、下一句 | `Alt+←`、`Alt+→` |
| 回退 1.5 秒 | `Alt+[` |
| 减速、加速（0.7 至 1.3 倍速） | `Ctrl+-`、`Ctrl+=` |
| 批改听写、进入下一句段 | `Enter`、`Ctrl+Enter` |

## 本地数据

如果导入反复失败，可以查看本机的错误日志。Windows 默认保存在 `%LOCALAPPDATA%\com.yucben.mora\import-errors.log`，源码版默认保存在 `data/clips/import-errors.log`。日志仅记录时间、失败阶段、原因类别和可用的 HTTP 状态码，最多占用 64 KiB。

Windows 桌面版把片段存放在 `%LOCALAPPDATA%\com.yucben.mora\clips`，源码版保存在 `data/clips/`。每个片段独占一个子目录。卸载前或备份练习资料时，复制整个 `clips` 目录。学习位置、听写草稿、收藏和自定义标题单独保存在浏览器或桌面应用中。

| 文件 | 内容 |
| --- | --- |
| `audio.wav` | 片段音频 |
| `video.mp4` | 可选的视频副本 |
| `segments.json` | 来源信息、章节、原文、句段和单词的起止时间 |
| `blindspots.md` | 该片段的历史盲点和手动记录 |

学习笔记单独存放在 `clips/.study-notes/`。备份时请包含这个隐藏目录和其中的原声音频。

在「选片」中打开「回收站」，可以恢复片段。选择「清空回收站」并确认后，Mora 会永久删除其中的片段。学习笔记和笔记原声会保留。旧版盲点记录会移到 `clips/.legacy-blindspots/<archive>/<id>/blindspots.md`。

Mora 只清理当前学习库和当前浏览器或桌面应用配置里与已删片段对应的听写草稿、学习位置、收藏和自定义标题。清空期间新写或改过的草稿会保留。若无法读取本机存储，Mora 会保留已存的草稿。

## 存储空间

在学习库打开「设置」，可查看学习内容、临时缓存和回收站各占多少空间。网页版和桌面版都能清理续传缓存。桌面版还能单独移除英语转写模型。移除后，下次转写会重新下载约 148 MB。导入和视频解析结束后才能清理。已保存的素材、进度、笔记、原声和精解会保留。永久删除素材需进入回收站另行确认。网页端的外部模型由运行环境管理。

## 在 Linux 或 WSL 中从源码启动

在 Linux 或 Windows 的 WSL 中准备好 Git、[Rust 稳定版](https://rustup.rs/)、Python 3.10 或更高版本，以及 [uv](https://docs.astral.sh/uv/)。在终端运行以下命令。

```bash
git clone https://github.com/yucben/mora.git
cd mora
cargo build --workspace --release --locked
./target/release/study-host
```

保持终端运行，在浏览器打开 [http://127.0.0.1:4173](http://127.0.0.1:4173)。使用 WSL 时，可以直接在 Windows 浏览器里打开这个地址。练习结束后，回到终端按 `Ctrl+C` 停止服务。

首次从源码导入时，uv 会下载导入依赖，转写程序会下载 Whisper 的 `base.en` 模型。打开网页后，按[练第一句](#练第一句)操作。

如果本机已有 faster-whisper 模型，可以在启动服务前用环境变量 `WHISPER_MODEL_DIR` 指定模型目录。要指定 uv 可执行文件的路径，设置 `STUDY_UV_BIN`。

[Windows 安装包构建与验证](docs/windows.md)

## 开发与验证

Rust 核心负责音频处理、听写批改和本地存储。HTTP 服务提供网页和接口，调用独立的 Python 进程导入片段。界面支持中英文切换。

[Rust 核心](crates/study-core/) · [HTTP 服务](crates/study-host/) · [导入脚本](scripts/ingest_worker.py) · [前端](ui/) · [术语表](GLOSSARY.md) · [架构决策](docs/adr/)

完成上面的 release 构建并安装 Node.js 后，在仓库根目录运行以下命令。浏览器测试会启动本地服务，用合成音频和模拟的 YouTube 导入流程检查四个阶段。

```bash
RUSTFLAGS="-D warnings" cargo test --workspace --locked
uv run --with numpy python3 -m unittest scripts/test_ingest_worker.py
node --check ui/i18n.js
node --check ui/app.js
node --test scripts/test*.mjs
uv run --with playwright playwright install chromium
uv run --with playwright python3 scripts/verify_e2e.py
uv run --with playwright python3 scripts/verify_theme.py
uv run --with playwright python3 scripts/verify_notes.py
uv run --with playwright --with numpy python3 scripts/verify_transcription.py
uv run --with playwright python3 scripts/verify_question_sources.py
```

如果 Linux 缺少 Chromium 依赖，可将安装命令换成 `uv run --with playwright playwright install --with-deps chromium`。

## 许可证

Mora 采用 [GNU 通用公共许可证第 3 版](LICENSE)（`GPL-3.0-only`）。Geist 和 Geist Mono 字体采用 [SIL 开放字体许可证 1.1](ui/fonts/OFL.txt)。

[离线词典和音标的来源与许可](ui/assets/dictionary.txt)
