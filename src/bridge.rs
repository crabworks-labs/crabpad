//! 桥协议：JS ↔ Rust 的 postMessage JSON 消息（规格 §4，P1 扩展）。
//! P0 子集：ready/windowMin/windowMax/windowClose/windowDrag。
//! P1 新增：fileOpen/fileSave/fileSaveAs/settingsGet/settingsPut/recentFiles。
//! P2 新增：sessionSave（会话快照落盘）/ sessionRestore（启动期会话下发）。
//! P3 新增：readImage（Markdown 预览本地图片读取 → imageData 回包）
//! / imagePaste（截图粘贴落盘 → imagePasted / imagePasteFailed 回包）
//! / backupSave·readBackup·clearBackups（定时备份与崩溃恢复 → recoveryCandidates / backupContent 回包）
//! / readLines·writeSlice·searchFile·searchCancel·searchFileExtract（大文件只读窗口/
//! 切片编辑/流式查找/命中行导出 → fileLarge / linesRead / sliceSaved / searchProgress /
//! searchResult / searchExtractResult 回包；P4 后台化：
//! searchFile 带 seq 走后台线程增量回包，searchCancel 使在途查询失效）
//! / cacheInfo·cacheSetUdf·cacheBrowse·cacheClean·portableSet（P3 Task 7 缓存位置与
//! 便携模式 → cacheInfoResult / cacheSetDone / cachePicked / cacheCleanScheduled /
//! portableSetDone 回包）
//! / P4 新增：workspaceOpen·workspaceList（文件夹工作区侧栏 → workspaceRoot /
//! workspaceEntries 回包）/ pickFolder（通用目录选择 → folderPicked 回包）
//! / searchInFiles·replaceInFiles（跨文件查找替换 → searchInFilesResult /
//! replaceInFilesResult 回包）/ runCommand（运行外部命令 → runCommandResult 回包）。
//! 白名单语义：未知 t / 非法载荷一律 Err，由调用方忽略。
//! 【镜像契约】本文件消息表必须与 ui/src/bridge/protocol.ts 保持一致。

use serde_json::Value;

use crate::find::{Condition, Connector, Rule};
use crate::meeting::Participant;

const MEETING_ID_MAX: usize = 128;
const MEETING_TITLE_MAX: usize = 256;
const MEETING_PROJECT_MAX: usize = 128;
const MEETING_PARTICIPANTS_MAX: usize = 128;
const PARTICIPANT_FIELD_MAX: usize = 256;

/// backupSave 单标签载荷（仅脏且有路径的标签；text = 当前编辑器内容）
pub(crate) struct BackupTab {
    pub path: String,
    pub text: String,
}

pub(crate) enum Inbound {
    Ready,
    WindowMin,
    WindowMax,
    WindowClose,
    WindowDrag,
    /// 打开文件；None = 宿主弹系统对话框
    FileOpen {
        path: Option<String>,
    },
    /// 保存到既有路径（encoding 省略 = UTF-8；bom 显式决定是否写 BOM，缺省保旧语义）
    FileSave {
        path: String,
        text: String,
        encoding: Option<String>,
        force: bool,
        bom: Option<bool>,
    },
    /// 另存为（弹对话框）
    FileSaveAs {
        text: String,
        encoding: Option<String>,
        bom: Option<bool>,
    },
    /// 按指定编码重读文件（编码转换「以…重读」；不做自动检测）→ fileReopened 回包
    FileReinterpret {
        path: String,
        encoding: String,
    },
    /// 请求 editor 设置子树
    SettingsGet,
    /// 更新 editor 设置子树（合并落盘）
    SettingsPut {
        editor: Value,
    },
    /// 请求最近文件列表
    RecentFiles,
    /// 会话快照落盘（tabs 数组原样持久化，宿主侧再规整/限幅）
    SessionSave {
        tabs: Value,
        active: i64,
    },
    /// 格式化请求（reqId 关联回包）：format ∈ {json, sql, markdown, xml}；
    /// action ∈ {format, minify, escape, unescape}（后三者仅 json——escape/unescape
    /// 为 JSON 字符串字面量互转，P4 右键菜单）
    FormatTextReq {
        req_id: i64,
        format: String,
        action: String,
        text: String,
    },
    /// 读取本地图片（P3 预览）：拒绝 `..` 路径穿越（与资源拦截同策略）
    ReadImage {
        path: String,
    },
    /// 截图粘贴落盘（P3）：base64 图片数据 + md 文件路径（None = 未保存标签，上层回错提示先保存）
    ImagePaste {
        data_base64: String,
        md_path: Option<String>,
    },
    /// 定时备份（P3 Task 5）：自动保存 tick 附带，仅脏且有路径的标签；无回包
    BackupSave {
        tabs: Vec<BackupTab>,
    },
    /// 读取某文件的备份文本（P3 Task 5 恢复流程用）→ backupContent 回包
    ReadBackup {
        path: String,
    },
    /// 清空全部备份（P3 Task 5 横幅「忽略并清除」）；无回包
    ClearBackups,
    /// 大文件行窗口读取（P3 Task 6）：encoding 来自 fileLarge 嗅探 → linesRead 回包
    ReadLines {
        path: String,
        encoding: Option<String>,
        start_line: i64,
        count: i64,
    },
    /// 大文件切片写回（P3 Task 6）：替换原文件 [startLine, endLine] → sliceSaved / fileIOError
    WriteSlice {
        path: String,
        encoding: Option<String>,
        start_line: i64,
        end_line: i64,
        total_lines_before: i64,
        text: String,
    },
    /// 大文件流式全文查找（P3 Task 6，P4 后台化）：条件语义与前端 engine.ts 镜像；
    /// seq = 前端查询序号（失效判定：宿主全局活动序号 ≠ seq 即停扫）。
    /// 后台线程执行 → searchProgress（进度）/ searchResult（增量批次 + 终包）回包
    SearchFile {
        seq: i64,
        path: String,
        encoding: Option<String>,
        conditions: Vec<Condition>,
    },
    /// 取消在途大文件查找（P4 后台化；面板关闭/切标签等「不再有新查询」场景）；
    /// 使宿主活动序号失效，扫描线程下个检查点退出；无回包
    SearchCancel,
    /// 命中行提取（查找面板「导出命中行」）：与 searchFile 同条件语义，流式复扫
    /// 收集命中行**全文**（行数/字符双上限截断）→ searchExtractResult 回包；
    /// 供前端开独立文档标签做大文件时间线分析
    SearchFileExtract {
        path: String,
        encoding: Option<String>,
        conditions: Vec<Condition>,
    },
    /// 缓存信息查询（P3 Task 7）→ cacheInfoResult 回包
    CacheInfo,
    /// 设置缓存位置（P3 Task 7，绝对路径）→ cacheSetDone 回包（重启生效）
    CacheSetUdf {
        path: String,
    },
    /// 浏览缓存目录（P3 Task 7，弹系统对话框）→ cachePicked 回包（null = 取消）
    CacheBrowse,
    /// 计划下次启动清理缓存（P3 Task 7；运行期 Runtime 锁目录无法即清）→ cacheCleanScheduled 回包
    CacheClean,
    /// 便携模式切换（P3 Task 7：迁移设置/会话/备份到 exe\Data\ 或迁回）→ portableSetDone 回包
    PortableSet {
        enabled: bool,
    },
    /// 打开工作区（P4：弹目录选择对话框）→ workspaceRoot 回包（null = 取消）
    WorkspaceOpen,
    /// 列目录一层（P4 工作区侧栏懒加载展开）→ workspaceEntries 回包
    WorkspaceList {
        path: String,
    },
    /// 查询最近工作区列表（P4 后迭代）→ recentWorkspacesList 回包
    RecentWorkspaces,
    /// 打开指定工作区（P4 后迭代；宿主校验目录存在）→ workspaceRoot 回包（null = 目录不存在）
    WorkspaceOpenPath {
        path: String,
    },
    /// 从最近工作区列表移除记录（P4 后迭代；仅删记录）→ recentWorkspacesList 回包
    WorkspaceRemove {
        path: String,
    },
    /// 设置/清除工作区别名（P4 后迭代；alias trim 空串 = 清除）→ recentWorkspacesList 回包
    WorkspaceAliasSet {
        path: String,
        alias: String,
    },
    /// 通用目录选择（P4 跨文件查找面板浏览按钮）→ folderPicked 回包（null = 取消）
    PickFolder,
    /// 跨文件查找（P4）：filters = 分号通配模式拆分列表（空 = 全部）→ searchInFilesResult 回包
    SearchInFiles {
        root: String,
        pattern: String,
        case_sensitive: bool,
        whole_word: bool,
        filters: Vec<String>,
    },
    /// 跨文件替换（P4）：载荷语义同 searchInFiles + replacement → replaceInFilesResult 回包
    ReplaceInFiles {
        root: String,
        pattern: String,
        replacement: String,
        case_sensitive: bool,
        whole_word: bool,
        filters: Vec<String>,
    },
    /// 运行外部命令（P4 运行菜单；宏替换由前端完成，宿主只负责分离启动）→ runCommandResult 回包
    RunCommand {
        command: String,
    },
    /// 选择对比目标文件（P4 文件对比：弹文件对话框）→ diffLoaded / diffCancelled 回包
    DiffPick,
    /// 插件列表查询（P-A 插件体系）→ pluginListResult 回包
    PluginList,
    /// 插件启用/禁用（P-A；写 settings.json plugins.enabled，重启生效）→ pluginSetEnabledResult 回包
    PluginSetEnabled {
        id: String,
        enabled: bool,
    },
    /// 插件卸载（P-A；删除插件目录，重启生效）→ pluginUninstallResult 回包
    PluginUninstall {
        id: String,
    },
    /// 内存占用查询（关于对话框实时监控）→ memInfoResult 回包
    MemInfo,
    /// 修剪工作集释放内存（主进程 + webhost 子进程）→ memReleaseResult 回包
    MemRelease,
    /* ---------- 会议纪要（M1 起；M6 起建会走 CreateDraft→StartDraft 两段式） ---------- */
    /// 创建仅落盘的草稿，不启动计时、录音或 ASR。
    MeetingCreateDraft {
        project: String,
        title: String,
        participants: Vec<Participant>,
    },
    /// 将指定已打开草稿切换为 recording；宿主随后启动录音管线。
    MeetingStartDraft {
        meeting_id: String,
    },
    /// 更新指定已打开会议的完整参会人档案。
    MeetingUpdateParticipants {
        meeting_id: String,
        participants: Vec<Participant>,
    },
    /// 暂停（计时冻结）→ meetingActionResult
    MeetingPause,
    /// 继续 → meetingActionResult
    MeetingResume,
    /// 结束会议（≠ 退出模式；转写收尾后转 done）→ meetingActionResult
    MeetingStop,
    /// 取消会议（目录保留）→ meetingActionResult
    MeetingCancel,
    /// 状态查询（事件丢失兜底轮询）→ meetingStatusResult
    MeetingStatus,
    /// 手工记录节流落盘（前端 2s 节流）→ meetingActionResult(action="notes")
    MeetingNotes {
        text: String,
    },
    /// 录音开（M1 预留，M2 接 WASAPI 采集线程）→ meetingActionResult
    MeetingRecordOn,
    /// 录音关（M1 预留）→ meetingActionResult
    MeetingRecordOff,
    /// 生成纪要（M3，设计 §6）：LLM 双源合并（手工记录 + 转写原文）→ minutes.md
    /// 落会话目录 → meetingSummaryResult 回包 + llmDone 事件；后台线程执行
    MeetingSummarize {
        text: String,
        title: Option<String>,
        participants: Option<Vec<String>>,
    },
    /// 转写段确认整理（M3，设计 §1 Otter 对标）：改说话人/文本 → meetingActionResult
    MeetingUpdateTranscript {
        seq: u32,
        speaker: String,
        text: String,
    },
    /// 段级翻译（LLM 短超时；译文落 transcripts[].translation）→ meetingActionResult
    MeetingTranslateSeg {
        meeting_id: String,
        seq: u32,
    },
    /// 单段重转（失败占位段重入 ASR 队列，按 seq upsert）→ meetingActionResult
    MeetingRetrySeg {
        meeting_id: String,
        seq: u32,
    },
    /// 会议历史列表（M4 后迭代：全部阶段会话）→ meetingListResult
    MeetingList,
    /// 打开会话（历史进入/恢复；载入 MEETING + 转写/笔记/纪要）→ meetingOpenResult
    MeetingOpen {
        id: String,
    },
    /// 主题改会话目录名（消毒+冲突去重）→ meetingActionResult
    MeetingRename {
        title: String,
    },
    /// 会议模式打开（本地 ASR 子进程自动拉起）→ meetingActionResult
    MeetingModeOn,
    /// 会议模式关闭（本地 ASR 子进程自动结束）→ meetingActionResult
    MeetingModeOff,
    /// 归档未完结会话（不恢复，直接落 cancelled）→ meetingActionResult
    MeetingArchive {
        id: String,
    },
    /// Execute migration from all recorded meeting roots into the active root.
    MeetingStorageMigrate,
    /// 资源管理器定位会话产物（minutes.md/notes.md；路径限会话目录内）→ meetingActionResult
    MeetingReveal {
        name: String,
    },
    /// 合并当前会话全部切片为完整录音（会议详情「总录音回放」）→ meetingAudioMergeResult
    MeetingAudioMerge,
    /// 会议检索（Task 7 宿主实装，补 Task 6 镜像欠账）：lexical → 宿主 FTS5 全文索引；
    /// semantic → 能力未启用显式降级；hybrid → 按 lexical 执行 + degraded 标记。
    /// 回包 meetingSearchResult{query,mode,items,degraded,error?}
    MeetingSearch {
        query: String,
        mode: MeetingSearchMode,
        project: Option<String>,
        limit: Option<u32>,
    },
    /// 会议设置（P7-M6）：读取 / 白名单清洗后浅合并写入 SQLite 权威
    MeetingSettingsGet,
    MeetingSettingsSet {
        patch: Value,
    },
    /// 参会人档案（会议域通讯录，SQLite participant_profiles 权威）
    MeetingProfilesGet,
    MeetingProfileSave {
        name: String,
        organization: String,
        title: String,
        contact: String,
    },
    MeetingProfileDelete {
        name: String,
    },
}

/// 检索模式（与 ui/src/bridge/protocol.ts MeetingSearchMode 严格镜像）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MeetingSearchMode {
    Lexical,
    Semantic,
    Hybrid,
}

impl MeetingSearchMode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            MeetingSearchMode::Lexical => "lexical",
            MeetingSearchMode::Semantic => "semantic",
            MeetingSearchMode::Hybrid => "hybrid",
        }
    }

    fn from_str(v: &str) -> Option<MeetingSearchMode> {
        match v {
            "lexical" => Some(MeetingSearchMode::Lexical),
            "semantic" => Some(MeetingSearchMode::Semantic),
            "hybrid" => Some(MeetingSearchMode::Hybrid),
            _ => None,
        }
    }
}

pub(crate) enum HostAction {
    Init,
    WindowMin,
    WindowMax,
    WindowClose,
    WindowDrag,
    FileOpen(Option<String>),
    FileSave {
        path: String,
        text: String,
        encoding: Option<String>,
        force: bool,
        bom: Option<bool>,
    },
    FileSaveAs {
        text: String,
        encoding: Option<String>,
        bom: Option<bool>,
    },
    FileReinterpret {
        path: String,
        encoding: String,
    },
    SettingsGet,
    SettingsPut(Value),
    RecentFiles,
    RecentWorkspaces,
    WorkspaceOpenPath(String),
    WorkspaceRemove(String),
    WorkspaceAliasSet {
        path: String,
        alias: String,
    },
    SessionSave {
        tabs: Value,
        active: i64,
    },
    FormatTextReq {
        req_id: i64,
        format: String,
        action: String,
        text: String,
    },
    ReadImage(String),
    ImagePaste {
        data_base64: String,
        md_path: Option<String>,
    },
    BackupSave(Vec<BackupTab>),
    ReadBackup(String),
    ClearBackups,
    ReadLines {
        path: String,
        encoding: Option<String>,
        start_line: i64,
        count: i64,
    },
    WriteSlice {
        path: String,
        encoding: Option<String>,
        start_line: i64,
        end_line: i64,
        total_lines_before: i64,
        text: String,
    },
    SearchFile {
        seq: i64,
        path: String,
        encoding: Option<String>,
        conditions: Vec<Condition>,
    },
    SearchCancel,
    SearchFileExtract {
        path: String,
        encoding: Option<String>,
        conditions: Vec<Condition>,
    },
    CacheInfo,
    CacheSetUdf(String),
    CacheBrowse,
    CacheClean,
    PortableSet(bool),
    WorkspaceOpen,
    WorkspaceList(String),
    PickFolder,
    SearchInFiles {
        root: String,
        pattern: String,
        case_sensitive: bool,
        whole_word: bool,
        filters: Vec<String>,
    },
    ReplaceInFiles {
        root: String,
        pattern: String,
        replacement: String,
        case_sensitive: bool,
        whole_word: bool,
        filters: Vec<String>,
    },
    RunCommand(String),
    DiffPick,
    PluginList,
    PluginSetEnabled {
        id: String,
        enabled: bool,
    },
    PluginUninstall(String),
    MemInfo,
    MemRelease,
    MeetingCreateDraft {
        project: String,
        title: String,
        participants: Vec<Participant>,
    },
    MeetingStartDraft {
        meeting_id: String,
    },
    MeetingUpdateParticipants {
        meeting_id: String,
        participants: Vec<Participant>,
    },
    MeetingPause,
    MeetingResume,
    MeetingStop,
    MeetingCancel,
    MeetingStatus,
    MeetingNotes {
        text: String,
    },
    MeetingRecordOn,
    MeetingRecordOff,
    MeetingSummarize {
        text: String,
        title: Option<String>,
        participants: Option<Vec<String>>,
    },
    MeetingUpdateTranscript {
        seq: u32,
        speaker: String,
        text: String,
    },
    MeetingTranslateSeg {
        meeting_id: String,
        seq: u32,
    },
    MeetingRetrySeg {
        meeting_id: String,
        seq: u32,
    },
    MeetingList,
    MeetingOpen {
        id: String,
    },
    MeetingRename {
        title: String,
    },
    MeetingModeOn,
    MeetingModeOff,
    MeetingArchive {
        id: String,
    },
    MeetingStorageMigrate,
    MeetingReveal {
        name: String,
    },
    MeetingAudioMerge,
    MeetingSearch {
        query: String,
        mode: MeetingSearchMode,
        project: Option<String>,
        limit: Option<u32>,
    },
    /// 会议设置读取/写入（P7-M6，配置库权威）
    MeetingSettingsGet,
    MeetingSettingsSet {
        patch: Value,
    },
    /// 参会人档案读取/保存/删除（SQLite participant_profiles 权威）
    MeetingProfilesGet,
    MeetingProfileSave {
        name: String,
        organization: String,
        title: String,
        contact: String,
    },
    MeetingProfileDelete {
        name: String,
    },
}

/// base64 形状校验（P3 imagePaste 桥层拦截；完整解码在 host::base64_decode）：
/// 非空、总长 4 的倍数、'=' 填充 ≤2 且仅居尾、余下字符均在标准字母表内
fn is_valid_base64(s: &str) -> bool {
    let body = s.trim_end_matches('=');
    !s.is_empty()
        && s.len() % 4 == 0
        && s.len() - body.len() <= 2
        && body
            .bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/'))
}

fn parse_meeting_id(v: &Value, command: &str) -> Result<String, String> {
    let id = v
        .get("meetingId")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{command} 缺少 meetingId"))?;
    let id = id.trim();
    if id.is_empty()
        || id.chars().count() > MEETING_ID_MAX
        || id.contains(['/', '\\'])
        || id.contains("..")
    {
        return Err(format!("{command} meetingId 非法"));
    }
    Ok(id.to_string())
}

fn parse_participants(v: Option<&Value>, command: &str) -> Result<Vec<Participant>, String> {
    let Some(array) = v.and_then(Value::as_array) else {
        return Err(format!("{command} participants 须为数组"));
    };
    if array.len() > MEETING_PARTICIPANTS_MAX {
        return Err(format!("{command} participants 过多"));
    }
    array
        .iter()
        .map(|item| {
            let object = item
                .as_object()
                .ok_or_else(|| format!("{command} participant 须为对象"))?;
            let field = |name: &str| -> Result<String, String> {
                let value = object
                    .get(name)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if value.chars().count() > PARTICIPANT_FIELD_MAX {
                    return Err(format!("{command} participant.{name} 过长"));
                }
                Ok(value.to_string())
            };
            let name = field("name")?;
            if name.is_empty() {
                return Err(format!("{command} participant.name 不能为空"));
            }
            Ok(Participant {
                name,
                organization: field("organization")?,
                title: field("title")?,
                contact: field("contact")?,
            })
        })
        .collect()
}

pub(crate) fn parse_inbound(raw: &str) -> Result<Inbound, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let t = v
        .get("t")
        .and_then(Value::as_str)
        .ok_or_else(|| "缺少 t 字段".to_string())?;
    match t {
        "ready" => Ok(Inbound::Ready),
        "windowMin" => Ok(Inbound::WindowMin),
        "windowMax" => Ok(Inbound::WindowMax),
        "windowClose" => Ok(Inbound::WindowClose),
        "windowDrag" => Ok(Inbound::WindowDrag),
        "fileOpen" => Ok(Inbound::FileOpen {
            path: v.get("path").and_then(Value::as_str).map(str::to_string),
        }),
        "fileSave" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "fileSave 缺少 path".to_string())?;
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "fileSave 缺少 text".to_string())?;
            Ok(Inbound::FileSave {
                path: path.to_string(),
                text: text.to_string(),
                encoding: v
                    .get("encoding")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                force: v.get("force").and_then(Value::as_bool).unwrap_or(false),
                bom: v.get("bom").and_then(Value::as_bool),
            })
        }
        "fileSaveAs" => {
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "fileSaveAs 缺少 text".to_string())?;
            Ok(Inbound::FileSaveAs {
                text: text.to_string(),
                encoding: v
                    .get("encoding")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                bom: v.get("bom").and_then(Value::as_bool),
            })
        }
        "fileReinterpret" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "fileReinterpret 缺少 path".to_string())?;
            let encoding = v
                .get("encoding")
                .and_then(Value::as_str)
                .ok_or_else(|| "fileReinterpret 缺少 encoding".to_string())?;
            Ok(Inbound::FileReinterpret {
                path: path.to_string(),
                encoding: encoding.to_string(),
            })
        }
        "settingsGet" => Ok(Inbound::SettingsGet),
        "settingsPut" => {
            let editor = v
                .get("editor")
                .cloned()
                .ok_or_else(|| "settingsPut 缺少 editor".to_string())?;
            Ok(Inbound::SettingsPut { editor })
        }
        "recentFiles" => Ok(Inbound::RecentFiles),
        "sessionSave" => {
            let tabs = v
                .get("tabs")
                .and_then(Value::as_array)
                .ok_or_else(|| "sessionSave 缺少 tabs 数组".to_string())?;
            Ok(Inbound::SessionSave {
                tabs: Value::Array(tabs.clone()),
                active: v.get("active").and_then(Value::as_i64).unwrap_or(0),
            })
        }
        "formatTextReq" => {
            let req_id = v
                .get("reqId")
                .and_then(Value::as_i64)
                .ok_or_else(|| "formatTextReq 缺少 reqId".to_string())?;
            if req_id <= 0 {
                return Err("reqId 须为正整数".to_string());
            }
            let format = v
                .get("format")
                .and_then(Value::as_str)
                .ok_or_else(|| "formatTextReq 缺少 format".to_string())?;
            if !matches!(format, "json" | "sql" | "markdown" | "xml") {
                return Err(format!("不支持的 format: {format}"));
            }
            let action = v
                .get("action")
                .and_then(Value::as_str)
                .ok_or_else(|| "formatTextReq 缺少 action".to_string())?;
            if !matches!(action, "format" | "minify" | "escape" | "unescape") {
                return Err(format!("不支持的 action: {action}"));
            }
            if matches!(action, "minify" | "escape" | "unescape") && format != "json" {
                return Err(format!("{action} 仅支持 JSON"));
            }
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "formatTextReq 缺少 text".to_string())?;
            Ok(Inbound::FormatTextReq {
                req_id,
                format: format.to_string(),
                action: action.to_string(),
                text: text.to_string(),
            })
        }
        "readImage" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "readImage 缺少 path".to_string())?;
            if path.contains("..") {
                return Err(format!("非法图片路径: {path}"));
            }
            Ok(Inbound::ReadImage {
                path: path.to_string(),
            })
        }
        "imagePaste" => {
            let data = v
                .get("dataBase64")
                .and_then(Value::as_str)
                .ok_or_else(|| "imagePaste 缺少 dataBase64".to_string())?;
            if !is_valid_base64(data) {
                return Err("imagePaste dataBase64 非法".to_string());
            }
            Ok(Inbound::ImagePaste {
                data_base64: data.to_string(),
                md_path: v.get("mdPath").and_then(Value::as_str).map(str::to_string),
            })
        }
        "backupSave" => {
            let arr = v
                .get("tabs")
                .and_then(Value::as_array)
                .ok_or_else(|| "backupSave 缺少 tabs 数组".to_string())?;
            let mut tabs = Vec::with_capacity(arr.len());
            for t in arr {
                let path = t
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "backupSave 条目缺少 path".to_string())?;
                let text = t
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "backupSave 条目缺少 text".to_string())?;
                tabs.push(BackupTab {
                    path: path.to_string(),
                    text: text.to_string(),
                });
            }
            Ok(Inbound::BackupSave { tabs })
        }
        "readBackup" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "readBackup 缺少 path".to_string())?;
            Ok(Inbound::ReadBackup {
                path: path.to_string(),
            })
        }
        "clearBackups" => Ok(Inbound::ClearBackups),
        "readLines" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "readLines 缺少 path".to_string())?;
            let start_line = v
                .get("startLine")
                .and_then(Value::as_i64)
                .ok_or_else(|| "readLines 缺少 startLine".to_string())?;
            if start_line < 1 {
                return Err("readLines startLine 须 ≥ 1".to_string());
            }
            let count = v
                .get("count")
                .and_then(Value::as_i64)
                .ok_or_else(|| "readLines 缺少 count".to_string())?;
            if count < 1 {
                return Err("readLines count 须 ≥ 1".to_string());
            }
            Ok(Inbound::ReadLines {
                path: path.to_string(),
                encoding: v
                    .get("encoding")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                start_line,
                count,
            })
        }
        "writeSlice" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "writeSlice 缺少 path".to_string())?;
            let num = |k: &str| {
                v.get(k)
                    .and_then(Value::as_i64)
                    .ok_or_else(|| format!("writeSlice 缺少 {k}"))
            };
            let start_line = num("startLine")?;
            let end_line = num("endLine")?;
            let total_lines_before = num("totalLinesBefore")?;
            if start_line < 1 || end_line < start_line {
                return Err("writeSlice 行号区间非法".to_string());
            }
            if total_lines_before < 1 {
                return Err("writeSlice totalLinesBefore 须 ≥ 1".to_string());
            }
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "writeSlice 缺少 text".to_string())?;
            Ok(Inbound::WriteSlice {
                path: path.to_string(),
                encoding: v
                    .get("encoding")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                start_line,
                end_line,
                total_lines_before,
                text: text.to_string(),
            })
        }
        "searchFile" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "searchFile 缺少 path".to_string())?;
            let seq = v
                .get("seq")
                .and_then(Value::as_i64)
                .ok_or_else(|| "searchFile 缺少 seq".to_string())?;
            if seq < 1 {
                return Err("searchFile seq 须 ≥ 1".to_string());
            }
            Ok(Inbound::SearchFile {
                seq,
                path: path.to_string(),
                encoding: v
                    .get("encoding")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                conditions: parse_find_conditions(&v, "searchFile")?,
            })
        }
        "searchCancel" => Ok(Inbound::SearchCancel),
        "searchFileExtract" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "searchFileExtract 缺少 path".to_string())?;
            Ok(Inbound::SearchFileExtract {
                path: path.to_string(),
                encoding: v
                    .get("encoding")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                conditions: parse_find_conditions(&v, "searchFileExtract")?,
            })
        }
        "cacheInfo" => Ok(Inbound::CacheInfo),
        "cacheSetUdf" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "cacheSetUdf 缺少 path".to_string())?;
            if path.trim().is_empty() {
                return Err("cacheSetUdf path 不能为空".to_string());
            }
            Ok(Inbound::CacheSetUdf {
                path: path.to_string(),
            })
        }
        "cacheBrowse" => Ok(Inbound::CacheBrowse),
        "cacheClean" => Ok(Inbound::CacheClean),
        "portableSet" => {
            let enabled = v
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or_else(|| "portableSet 缺少 enabled 布尔值".to_string())?;
            Ok(Inbound::PortableSet { enabled })
        }
        "workspaceOpen" => Ok(Inbound::WorkspaceOpen),
        "recentWorkspaces" => Ok(Inbound::RecentWorkspaces),
        "workspaceOpenPath" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "workspaceOpenPath 缺少 path".to_string())?;
            if path.trim().is_empty() {
                return Err("workspaceOpenPath path 不能为空".to_string());
            }
            Ok(Inbound::WorkspaceOpenPath {
                path: path.to_string(),
            })
        }
        "workspaceRemove" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "workspaceRemove 缺少 path".to_string())?;
            if path.trim().is_empty() {
                return Err("workspaceRemove path 不能为空".to_string());
            }
            Ok(Inbound::WorkspaceRemove {
                path: path.to_string(),
            })
        }
        "workspaceAliasSet" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "workspaceAliasSet 缺少 path".to_string())?;
            if path.trim().is_empty() {
                return Err("workspaceAliasSet path 不能为空".to_string());
            }
            let alias = v
                .get("alias")
                .and_then(Value::as_str)
                .ok_or_else(|| "workspaceAliasSet 缺少 alias".to_string())?;
            Ok(Inbound::WorkspaceAliasSet {
                path: path.to_string(),
                alias: alias.to_string(),
            })
        }
        "workspaceList" => {
            let path = v
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| "workspaceList 缺少 path".to_string())?;
            if path.trim().is_empty() {
                return Err("workspaceList path 不能为空".to_string());
            }
            Ok(Inbound::WorkspaceList {
                path: path.to_string(),
            })
        }
        "pickFolder" => Ok(Inbound::PickFolder),
        "searchInFiles" | "replaceInFiles" => {
            let is_replace = t == "replaceInFiles";
            let root = v
                .get("root")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{t} 缺少 root"))?;
            if root.trim().is_empty() {
                return Err(format!("{t} root 不能为空"));
            }
            let pattern = v
                .get("pattern")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{t} 缺少 pattern"))?;
            if pattern.is_empty() {
                return Err(format!("{t} pattern 不能为空"));
            }
            let replacement = if is_replace {
                v.get("replacement")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "replaceInFiles 缺少 replacement".to_string())?
                    .to_string()
            } else {
                String::new()
            };
            let case_sensitive = v
                .get("caseSensitive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let whole_word = v.get("wholeWord").and_then(Value::as_bool).unwrap_or(false);
            let filters = parse_filters(v.get("filters"))?;
            if is_replace {
                Ok(Inbound::ReplaceInFiles {
                    root: root.to_string(),
                    pattern: pattern.to_string(),
                    replacement,
                    case_sensitive,
                    whole_word,
                    filters,
                })
            } else {
                Ok(Inbound::SearchInFiles {
                    root: root.to_string(),
                    pattern: pattern.to_string(),
                    case_sensitive,
                    whole_word,
                    filters,
                })
            }
        }
        "runCommand" => {
            let command = v
                .get("command")
                .and_then(Value::as_str)
                .ok_or_else(|| "runCommand 缺少 command".to_string())?;
            if command.trim().is_empty() {
                return Err("runCommand command 不能为空".to_string());
            }
            Ok(Inbound::RunCommand {
                command: command.to_string(),
            })
        }
        "diffPick" => Ok(Inbound::DiffPick),
        "pluginList" => Ok(Inbound::PluginList),
        "pluginSetEnabled" => {
            let id = v
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "pluginSetEnabled 缺少 id".to_string())?;
            if !crate::plugins::is_valid_plugin_id(id) {
                return Err(format!("非法插件 id: {id}"));
            }
            let enabled = v
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or_else(|| "pluginSetEnabled 缺少 enabled 布尔值".to_string())?;
            Ok(Inbound::PluginSetEnabled {
                id: id.to_string(),
                enabled,
            })
        }
        "pluginUninstall" => {
            let id = v
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "pluginUninstall 缺少 id".to_string())?;
            if !crate::plugins::is_valid_plugin_id(id) {
                return Err(format!("非法插件 id: {id}"));
            }
            Ok(Inbound::PluginUninstall { id: id.to_string() })
        }
        "memInfo" => Ok(Inbound::MemInfo),
        "memRelease" => Ok(Inbound::MemRelease),
        /* ---------- 会议纪要（M1） ---------- */
        "meetingCreateDraft" => {
            let project = v
                .get("project")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if project.chars().count() > MEETING_PROJECT_MAX {
                return Err("meetingCreateDraft project 过长".into());
            }
            let title = v
                .get("title")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingCreateDraft 缺少 title".to_string())?
                .trim();
            if title.is_empty() {
                return Err("meetingCreateDraft title 不能为空".into());
            }
            if title.chars().count() > MEETING_TITLE_MAX {
                return Err("meetingCreateDraft title 过长".into());
            }
            Ok(Inbound::MeetingCreateDraft {
                project: project.to_string(),
                title: title.to_string(),
                participants: parse_participants(v.get("participants"), "meetingCreateDraft")?,
            })
        }
        "meetingStartDraft" => Ok(Inbound::MeetingStartDraft {
            meeting_id: parse_meeting_id(&v, "meetingStartDraft")?,
        }),
        "meetingUpdateParticipants" => Ok(Inbound::MeetingUpdateParticipants {
            meeting_id: parse_meeting_id(&v, "meetingUpdateParticipants")?,
            participants: parse_participants(v.get("participants"), "meetingUpdateParticipants")?,
        }),
        "meetingPause" => Ok(Inbound::MeetingPause),
        "meetingResume" => Ok(Inbound::MeetingResume),
        "meetingStop" => Ok(Inbound::MeetingStop),
        "meetingCancel" => Ok(Inbound::MeetingCancel),
        "meetingStatus" => Ok(Inbound::MeetingStatus),
        "meetingNotes" => {
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingNotes 缺少 text".to_string())?;
            Ok(Inbound::MeetingNotes {
                text: text.to_string(),
            })
        }
        "meetingRecordOn" => Ok(Inbound::MeetingRecordOn),
        "meetingRecordOff" => Ok(Inbound::MeetingRecordOff),
        "meetingSummarize" => {
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingSummarize 缺少 text".to_string())?;
            let title = v.get("title").and_then(Value::as_str).map(str::to_string);
            let participants = v.get("participants").and_then(Value::as_array).map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            });
            Ok(Inbound::MeetingSummarize {
                text: text.to_string(),
                title,
                participants,
            })
        }
        "meetingUpdateTranscript" => {
            let seq = v
                .get("seq")
                .and_then(Value::as_u64)
                .ok_or_else(|| "meetingUpdateTranscript 缺少 seq".to_string())?;
            if seq > u32::MAX as u64 {
                return Err("meetingUpdateTranscript seq 越界".to_string());
            }
            let speaker = v
                .get("speaker")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingUpdateTranscript 缺少 speaker".to_string())?;
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingUpdateTranscript 缺少 text".to_string())?;
            Ok(Inbound::MeetingUpdateTranscript {
                seq: seq as u32,
                speaker: speaker.to_string(),
                text: text.to_string(),
            })
        }
        "meetingTranslateSeg" | "meetingRetrySeg" => {
            let seq = v
                .get("seq")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{t} 缺少 seq"))?;
            if seq > u32::MAX as u64 {
                return Err(format!("{t} seq 越界"));
            }
            let meeting_id = v
                .get("meetingId")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty() && m.chars().count() <= 128)
                .ok_or_else(|| format!("{t} 缺少 meetingId"))?;
            let inbound = if t == "meetingTranslateSeg" {
                Inbound::MeetingTranslateSeg {
                    meeting_id: meeting_id.to_string(),
                    seq: seq as u32,
                }
            } else {
                Inbound::MeetingRetrySeg {
                    meeting_id: meeting_id.to_string(),
                    seq: seq as u32,
                }
            };
            Ok(inbound)
        }
        "meetingList" => Ok(Inbound::MeetingList),
        "meetingOpen" => {
            let id = v
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingOpen 缺少 id".to_string())?;
            Ok(Inbound::MeetingOpen { id: id.to_string() })
        }
        "meetingRename" => {
            let title = v
                .get("title")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingRename 缺少 title".to_string())?;
            Ok(Inbound::MeetingRename {
                title: title.to_string(),
            })
        }
        "meetingModeOn" => Ok(Inbound::MeetingModeOn),
        "meetingModeOff" => Ok(Inbound::MeetingModeOff),
        "meetingArchive" => {
            let id = v
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingArchive 缺少 id".to_string())?;
            Ok(Inbound::MeetingArchive { id: id.to_string() })
        }
        "meetingStorageMigrate" => Ok(Inbound::MeetingStorageMigrate),
        "meetingReveal" => {
            let name = v
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingReveal 缺少 name".to_string())?;
            Ok(Inbound::MeetingReveal {
                name: name.to_string(),
            })
        }
        "meetingAudioMerge" => Ok(Inbound::MeetingAudioMerge),
        "meetingSearch" => {
            let query = v
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingSearch 缺少 query".to_string())?
                .trim();
            if query.is_empty() {
                return Err("meetingSearch query 不能为空".into());
            }
            if query.chars().count() > 256 {
                return Err("meetingSearch query 过长".into());
            }
            let mode = v
                .get("mode")
                .and_then(Value::as_str)
                .and_then(MeetingSearchMode::from_str)
                .ok_or_else(|| "meetingSearch mode 非法".to_string())?;
            let project = v
                .get("project")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_string);
            let limit = v
                .get("limit")
                .and_then(Value::as_u64)
                .filter(|n| *n > 0)
                .map(|n| n.min(200) as u32);
            Ok(Inbound::MeetingSearch {
                query: query.to_string(),
                mode,
                project,
                limit,
            })
        }
        "meetingSettingsGet" => Ok(Inbound::MeetingSettingsGet),
        "meetingSettingsSet" => {
            let patch = v
                .get("patch")
                .cloned()
                .filter(Value::is_object)
                .ok_or_else(|| "meetingSettingsSet 缺少 patch 对象".to_string())?;
            Ok(Inbound::MeetingSettingsSet { patch })
        }
        "meetingProfilesGet" => Ok(Inbound::MeetingProfilesGet),
        "meetingProfileSave" => {
            let field = |key: &str| -> Result<String, String> {
                v.get(key)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| format!("meetingProfileSave 缺少 {key}"))
            };
            Ok(Inbound::MeetingProfileSave {
                name: field("name")?,
                organization: field("organization")?,
                title: field("title")?,
                contact: field("contact")?,
            })
        }
        "meetingProfileDelete" => {
            let name = v
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "meetingProfileDelete 缺少 name".to_string())?;
            Ok(Inbound::MeetingProfileDelete {
                name: name.to_string(),
            })
        }
        other => Err(format!("未知消息类型: {other}")),
    }
}

/// 查找条件链载荷解析（searchFile / searchFileExtract 共用，语义与前端 engine.ts 镜像）：
/// 非空数组；rule/connector 白名单；text 允许空串（由查找层统一判 false）；caseSensitive 缺省 false
fn parse_find_conditions(v: &Value, cmd: &str) -> Result<Vec<Condition>, String> {
    let arr = v
        .get("conditions")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{cmd} 缺少 conditions 数组"))?;
    if arr.is_empty() {
        return Err(format!("{cmd} conditions 不能为空"));
    }
    let mut conditions = Vec::with_capacity(arr.len());
    for c in arr {
        let rule = c
            .get("rule")
            .and_then(Value::as_str)
            .and_then(Rule::from_protocol)
            .ok_or_else(|| format!("{cmd} 条件 rule 非法"))?;
        let text = c
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{cmd} 条件缺少 text"))?;
        let connector = match c.get("connector") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(
                Connector::from_protocol(s)
                    .ok_or_else(|| format!("{cmd} 条件 connector 非法"))?,
            ),
            Some(_) => return Err(format!("{cmd} 条件 connector 非法")),
        };
        conditions.push(Condition {
            connector,
            rule,
            text: text.to_string(),
            case_sensitive: c
                .get("caseSensitive")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    }
    Ok(conditions)
}

/// filters 载荷解析：字符串数组，逐项 trim、去空（空串模式无意义）；缺省 = 空（全部文件）
fn parse_filters(v: Option<&Value>) -> Result<Vec<String>, String> {
    match v {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for f in arr {
                let s = f.as_str().ok_or("filters 须为字符串数组")?;
                let t = s.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
            Ok(out)
        }
        Some(_) => Err("filters 须为字符串数组".to_string()),
    }
}

pub(crate) fn handle(msg: Inbound) -> HostAction {
    match msg {
        Inbound::Ready => HostAction::Init,
        Inbound::WindowMin => HostAction::WindowMin,
        Inbound::WindowMax => HostAction::WindowMax,
        Inbound::WindowClose => HostAction::WindowClose,
        Inbound::WindowDrag => HostAction::WindowDrag,
        Inbound::FileOpen { path } => HostAction::FileOpen(path),
        Inbound::FileSave {
            path,
            text,
            encoding,
            force,
            bom,
        } => HostAction::FileSave {
            path,
            text,
            encoding,
            force,
            bom,
        },
        Inbound::FileSaveAs { text, encoding, bom } => {
            HostAction::FileSaveAs { text, encoding, bom }
        }
        Inbound::FileReinterpret { path, encoding } => {
            HostAction::FileReinterpret { path, encoding }
        }
        Inbound::SettingsGet => HostAction::SettingsGet,
        Inbound::SettingsPut { editor } => HostAction::SettingsPut(editor),
        Inbound::RecentFiles => HostAction::RecentFiles,
        Inbound::RecentWorkspaces => HostAction::RecentWorkspaces,
        Inbound::WorkspaceOpenPath { path } => HostAction::WorkspaceOpenPath(path),
        Inbound::WorkspaceRemove { path } => HostAction::WorkspaceRemove(path),
        Inbound::WorkspaceAliasSet { path, alias } => HostAction::WorkspaceAliasSet { path, alias },
        Inbound::SessionSave { tabs, active } => HostAction::SessionSave { tabs, active },
        Inbound::FormatTextReq {
            req_id,
            format,
            action,
            text,
        } => HostAction::FormatTextReq {
            req_id,
            format,
            action,
            text,
        },
        Inbound::ReadImage { path } => HostAction::ReadImage(path),
        Inbound::ImagePaste {
            data_base64,
            md_path,
        } => HostAction::ImagePaste {
            data_base64,
            md_path,
        },
        Inbound::BackupSave { tabs } => HostAction::BackupSave(tabs),
        Inbound::ReadBackup { path } => HostAction::ReadBackup(path),
        Inbound::ClearBackups => HostAction::ClearBackups,
        Inbound::ReadLines {
            path,
            encoding,
            start_line,
            count,
        } => HostAction::ReadLines {
            path,
            encoding,
            start_line,
            count,
        },
        Inbound::WriteSlice {
            path,
            encoding,
            start_line,
            end_line,
            total_lines_before,
            text,
        } => HostAction::WriteSlice {
            path,
            encoding,
            start_line,
            end_line,
            total_lines_before,
            text,
        },
        Inbound::SearchFile {
            seq,
            path,
            encoding,
            conditions,
        } => HostAction::SearchFile {
            seq,
            path,
            encoding,
            conditions,
        },
        Inbound::SearchCancel => HostAction::SearchCancel,
        Inbound::SearchFileExtract {
            path,
            encoding,
            conditions,
        } => HostAction::SearchFileExtract {
            path,
            encoding,
            conditions,
        },
        Inbound::CacheInfo => HostAction::CacheInfo,
        Inbound::CacheSetUdf { path } => HostAction::CacheSetUdf(path),
        Inbound::CacheBrowse => HostAction::CacheBrowse,
        Inbound::CacheClean => HostAction::CacheClean,
        Inbound::PortableSet { enabled } => HostAction::PortableSet(enabled),
        Inbound::WorkspaceOpen => HostAction::WorkspaceOpen,
        Inbound::WorkspaceList { path } => HostAction::WorkspaceList(path),
        Inbound::PickFolder => HostAction::PickFolder,
        Inbound::SearchInFiles {
            root,
            pattern,
            case_sensitive,
            whole_word,
            filters,
        } => HostAction::SearchInFiles {
            root,
            pattern,
            case_sensitive,
            whole_word,
            filters,
        },
        Inbound::ReplaceInFiles {
            root,
            pattern,
            replacement,
            case_sensitive,
            whole_word,
            filters,
        } => HostAction::ReplaceInFiles {
            root,
            pattern,
            replacement,
            case_sensitive,
            whole_word,
            filters,
        },
        Inbound::RunCommand { command } => HostAction::RunCommand(command),
        Inbound::DiffPick => HostAction::DiffPick,
        Inbound::PluginList => HostAction::PluginList,
        Inbound::PluginSetEnabled { id, enabled } => HostAction::PluginSetEnabled { id, enabled },
        Inbound::PluginUninstall { id } => HostAction::PluginUninstall(id),
        Inbound::MemInfo => HostAction::MemInfo,
        Inbound::MemRelease => HostAction::MemRelease,
        Inbound::MeetingCreateDraft {
            project,
            title,
            participants,
        } => HostAction::MeetingCreateDraft {
            project,
            title,
            participants,
        },
        Inbound::MeetingStartDraft { meeting_id } => HostAction::MeetingStartDraft { meeting_id },
        Inbound::MeetingUpdateParticipants {
            meeting_id,
            participants,
        } => HostAction::MeetingUpdateParticipants {
            meeting_id,
            participants,
        },
        Inbound::MeetingPause => HostAction::MeetingPause,
        Inbound::MeetingResume => HostAction::MeetingResume,
        Inbound::MeetingStop => HostAction::MeetingStop,
        Inbound::MeetingCancel => HostAction::MeetingCancel,
        Inbound::MeetingStatus => HostAction::MeetingStatus,
        Inbound::MeetingNotes { text } => HostAction::MeetingNotes { text },
        Inbound::MeetingRecordOn => HostAction::MeetingRecordOn,
        Inbound::MeetingRecordOff => HostAction::MeetingRecordOff,
        Inbound::MeetingSummarize {
            text,
            title,
            participants,
        } => HostAction::MeetingSummarize {
            text,
            title,
            participants,
        },
        Inbound::MeetingUpdateTranscript { seq, speaker, text } => {
            HostAction::MeetingUpdateTranscript { seq, speaker, text }
        }
        Inbound::MeetingList => HostAction::MeetingList,
        Inbound::MeetingOpen { id } => HostAction::MeetingOpen { id },
        Inbound::MeetingRename { title } => HostAction::MeetingRename { title },
        Inbound::MeetingModeOn => HostAction::MeetingModeOn,
        Inbound::MeetingModeOff => HostAction::MeetingModeOff,
        Inbound::MeetingArchive { id } => HostAction::MeetingArchive { id },
        Inbound::MeetingStorageMigrate => HostAction::MeetingStorageMigrate,
        Inbound::MeetingReveal { name } => HostAction::MeetingReveal { name },
        Inbound::MeetingAudioMerge => HostAction::MeetingAudioMerge,
        Inbound::MeetingSearch {
            query,
            mode,
            project,
            limit,
        } => HostAction::MeetingSearch {
            query,
            mode,
            project,
            limit,
        },
        Inbound::MeetingSettingsGet => HostAction::MeetingSettingsGet,
        Inbound::MeetingSettingsSet { patch } => HostAction::MeetingSettingsSet { patch },
        Inbound::MeetingProfilesGet => HostAction::MeetingProfilesGet,
        Inbound::MeetingProfileSave {
            name,
            organization,
            title,
            contact,
        } => HostAction::MeetingProfileSave {
            name,
            organization,
            title,
            contact,
        },
        Inbound::MeetingProfileDelete { name } => HostAction::MeetingProfileDelete { name },
        Inbound::MeetingTranslateSeg { meeting_id, seq } => {
            HostAction::MeetingTranslateSeg { meeting_id, seq }
        }
        Inbound::MeetingRetrySeg { meeting_id, seq } => {
            HostAction::MeetingRetrySeg { meeting_id, seq }
        }
    }
}

pub(crate) fn outbound_init() -> String {
    r#"{"t":"init","ok":true}"#.to_string()
}

/// 文件打开成功（text/encoding/format 供 Monaco 建模；bom = 头部检出 BOM，
/// 前端挂 DocTab 决定保存是否写回 + 状态栏 BOM 菜单可用性）
pub(crate) fn outbound_file_opened(
    path: &str,
    text: &str,
    encoding: &str,
    format: &str,
    bom: bool,
) -> String {
    serde_json::json!({ "t": "fileOpened", "path": path, "text": text, "encoding": encoding, "format": format, "bom": bom }).to_string()
}

/// 文件打开取消（对话框被关掉）
pub(crate) fn outbound_file_open_cancelled() -> String {
    r#"{"t":"fileOpenCancelled"}"#.to_string()
}

/// 按指定编码重读完成（编码转换「以…重读」）：形状同 fileOpened（text 已按目标编码
/// 解码；encoding = 目标编码名；bom = 目标编码下的 BOM 判定），前端挂既有标签替换内容
pub(crate) fn outbound_file_reopened(
    path: &str,
    text: &str,
    encoding: &str,
    format: &str,
    bom: bool,
) -> String {
    serde_json::json!({ "t": "fileReopened", "path": path, "text": text, "encoding": encoding, "format": format, "bom": bom }).to_string()
}

/// 对比目标读取完成（P4 文件对比）：形状同 fileOpened，但前端挂活动标签 diffTarget 不建标签
pub(crate) fn outbound_diff_loaded(path: &str, text: &str, encoding: &str, format: &str) -> String {
    serde_json::json!({ "t": "diffLoaded", "path": path, "text": text, "encoding": encoding, "format": format }).to_string()
}

/// 对比文件选择取消（P4 文件对比）
pub(crate) fn outbound_diff_cancelled() -> String {
    r#"{"t":"diffCancelled"}"#.to_string()
}

/// 文件保存成功
pub(crate) fn outbound_file_saved(path: &str) -> String {
    serde_json::json!({ "t": "fileSaved", "path": path }).to_string()
}

/// 原路径文件不存在（被移动/删除）且未带 force：先不写盘，交前端确认是否重建
pub(crate) fn outbound_file_save_missing(path: &str) -> String {
    serde_json::json!({ "t": "fileSaveMissing", "path": path }).to_string()
}

/// 文件 IO 错误（op: "open" | "save" | "saveAs"）
pub(crate) fn outbound_file_io_error(op: &str, error: &str) -> String {
    serde_json::json!({ "t": "fileIOError", "op": op, "error": error }).to_string()
}

/// 设置加载（editor 子树）
pub(crate) fn outbound_settings_loaded(editor: &Value) -> String {
    serde_json::json!({ "t": "settingsLoaded", "editor": editor }).to_string()
}

/// 最近文件列表
pub(crate) fn outbound_recent_files(files: &[String]) -> String {
    serde_json::json!({ "t": "recentFiles", "files": files }).to_string()
}

/// 最近工作区列表回包（P4 后迭代；paths 置顶最新；aliases = path→别名映射，仅含已设项）
pub(crate) fn outbound_recent_workspaces(records: &[crate::settings::WorkspaceRecord]) -> String {
    let paths: Vec<&str> = records.iter().map(|r| r.path.as_str()).collect();
    let aliases: serde_json::Map<String, Value> = records
        .iter()
        .filter_map(|r| {
            r.alias
                .as_ref()
                .map(|a| (r.path.clone(), Value::String(a.clone())))
        })
        .collect();
    let mut obj = serde_json::json!({ "t": "recentWorkspacesList", "paths": paths });
    if !aliases.is_empty() {
        obj["aliases"] = Value::Object(aliases);
    }
    obj.to_string()
}

/// 会话恢复（启动期紧随 init 下发；null = 无可恢复会话，前端不必等待）
pub(crate) fn outbound_session_restore(session: Option<&Value>) -> String {
    serde_json::json!({ "t": "sessionRestore", "session": session }).to_string()
}

/// 格式化结果回包（reqId 关联）：成功无 error 字段；失败 text 为空串、error 为错误信息
pub(crate) fn outbound_format_resp(req_id: i64, text: &str, error: Option<&str>) -> String {
    match error {
        Some(e) => {
            serde_json::json!({ "t": "formatTextResp", "reqId": req_id, "text": text, "error": e })
        }
        None => serde_json::json!({ "t": "formatTextResp", "reqId": req_id, "text": text }),
    }
    .to_string()
}

/// 图片读取回包（P3 预览）：成功无 error 字段、dataUrl = data:<mime>;base64,…；
/// 失败 dataUrl 为空串、error 为错误信息
pub(crate) fn outbound_image_data(path: &str, data_url: &str, error: Option<&str>) -> String {
    match error {
        Some(e) => {
            serde_json::json!({ "t": "imageData", "path": path, "dataUrl": data_url, "error": e })
        }
        None => serde_json::json!({ "t": "imageData", "path": path, "dataUrl": data_url }),
    }
    .to_string()
}

/// 截图粘贴成功（P3）：path = 相对 md 目录的引用路径（'/' 分隔，可直接入 Markdown）
pub(crate) fn outbound_image_pasted(path: &str) -> String {
    serde_json::json!({ "t": "imagePasted", "path": path }).to_string()
}

/// 截图粘贴失败（P3）：error 为用户可读提示（未保存标签 / 无法识别格式 / IO 失败等）
pub(crate) fn outbound_image_paste_failed(error: &str) -> String {
    serde_json::json!({ "t": "imagePasteFailed", "error": error }).to_string()
}

/// 崩溃恢复候选（P3 Task 5）：启动期紧随 sessionRestore 下发（空列表不下发）；
/// files = [{path=原路径, bak=备份文件名}]，前端据此显示横幅并走恢复/清除
pub(crate) fn outbound_recovery_candidates(files: &[(String, String)]) -> String {
    let arr: Vec<_> = files
        .iter()
        .map(|(p, b)| serde_json::json!({ "path": p, "bak": b }))
        .collect();
    serde_json::json!({ "t": "recoveryCandidates", "files": arr }).to_string()
}

/// 备份文本回包（P3 Task 5）：成功无 error 字段；失败 text 为空串、error 为错误信息
pub(crate) fn outbound_backup_content(path: &str, text: &str, error: Option<&str>) -> String {
    match error {
        Some(e) => {
            serde_json::json!({ "t": "backupContent", "path": path, "text": text, "error": e })
        }
        None => serde_json::json!({ "t": "backupContent", "path": path, "text": text }),
    }
    .to_string()
}

/// 大文件通知（P3 Task 6）：fileOpen 遇超阈值文件时以此代替 fileOpened——
/// 前端进入只读窗口模式，按需 readLines 分窗加载（sizeBytes/encoding/format 来自 64KB 嗅探）
pub(crate) fn outbound_file_large(
    path: &str,
    size_bytes: u64,
    encoding: &str,
    format: &str,
    bom: bool,
) -> String {
    serde_json::json!({
        "t": "fileLarge", "path": path, "sizeBytes": size_bytes,
        "encoding": encoding, "format": format, "bom": bom,
    })
    .to_string()
}

/// 行窗口回包（P3 Task 6）：startLine/count 为实际服务值（count 在 EOF 处可小于请求）
pub(crate) fn outbound_lines_read(
    path: &str,
    start_line: u64,
    count: u64,
    total_lines: u64,
    text: &str,
) -> String {
    serde_json::json!({
        "t": "linesRead", "path": path, "startLine": start_line,
        "count": count, "totalLines": total_lines, "text": text,
    })
    .to_string()
}

/// 流式查找进度回包（P4 后台化，2026-09-21 进度条重做）：scannedBytes/totalBytes
/// 供前端画真实字节比例进度条（行数对 KB/MB 级行密集文件无感）
pub(crate) fn outbound_search_progress(
    path: &str,
    seq: i64,
    scanned_lines: u64,
    hits: usize,
    scanned_bytes: u64,
    total_bytes: u64,
) -> String {
    serde_json::json!({
        "t": "searchProgress", "path": path, "seq": seq,
        "scannedLines": scanned_lines, "hits": hits,
        "scannedBytes": scanned_bytes, "totalBytes": total_bytes,
    })
    .to_string()
}

/// 流式查找回包（P3 Task 6，P4 后台化增量）：lines = 本批新增命中行号（1-based 升序）；
/// done=false 为增量批次（先到先跳）；done=true 为终包（truncated = 达 10000 上限截断）
pub(crate) fn outbound_search_result(
    path: &str,
    seq: i64,
    lines: &[u64],
    truncated: bool,
    done: bool,
) -> String {
    serde_json::json!({
        "t": "searchResult", "path": path, "seq": seq,
        "lines": lines, "truncated": truncated, "done": done,
    })
    .to_string()
}

/// 命中行提取回包（查找面板「导出命中行」）：text = 命中行按文件序拼接（无尾随换行）；
/// hits = 提取行数；truncated = 达行数/字符上限截断
pub(crate) fn outbound_search_extract_result(
    path: &str,
    text: &str,
    hits: usize,
    truncated: bool,
) -> String {
    serde_json::json!({
        "t": "searchExtractResult", "path": path, "text": text,
        "hits": hits, "truncated": truncated,
    })
    .to_string()
}

/// 切片写回成功（P3 Task 6）：totalLines = 写回后的新总行数（前端据此刷新映射）
pub(crate) fn outbound_slice_saved(path: &str, total_lines: u64) -> String {
    serde_json::json!({ "t": "sliceSaved", "path": path, "totalLines": total_lines }).to_string()
}

/// 缓存信息（P3 Task 7）：udfPath = 设置值（null = 默认）；sizeBytes 为当前生效 UDF
/// 递归体积（超 5 万文件 -1 = 未知）；portable 为 marker 权威判定；
/// restartNeeded = 期望 UDF 与本次启动实际使用的不一致（改缓存位置后未重启）
pub(crate) fn outbound_cache_info(
    udf_path: Option<&str>,
    size_bytes: i64,
    portable: bool,
    restart_needed: bool,
) -> String {
    serde_json::json!({
        "t": "cacheInfoResult", "udfPath": udf_path,
        "sizeBytes": size_bytes, "portable": portable, "restartNeeded": restart_needed,
    })
    .to_string()
}

/// 缓存位置设置结果（P3 Task 7）：成功无 error 字段且 restartNeeded=true（重启生效）；
/// 失败 restartNeeded=false + error 为用户可读提示（非绝对路径 / 目录不可写 / 便携锁定）
pub(crate) fn outbound_cache_set_done(error: Option<&str>) -> String {
    match error {
        Some(e) => serde_json::json!({ "t": "cacheSetDone", "restartNeeded": false, "error": e }),
        None => serde_json::json!({ "t": "cacheSetDone", "restartNeeded": true }),
    }
    .to_string()
}

/// 目录选择结果（P3 Task 7）：path = null 表示用户取消
pub(crate) fn outbound_cache_picked(path: Option<&str>) -> String {
    serde_json::json!({ "t": "cachePicked", "path": path }).to_string()
}

/// 清理已计划（P3 Task 7）：下次启动时在 WebHost 创建前清空 UDF 内容
pub(crate) fn outbound_cache_clean_scheduled() -> String {
    r#"{"t":"cacheCleanScheduled"}"#.to_string()
}

/// 便携模式切换结果（P3 Task 7）：成功 restartNeeded=true（重启生效）；失败附 error
pub(crate) fn outbound_portable_set_done(error: Option<&str>) -> String {
    match error {
        Some(e) => {
            serde_json::json!({ "t": "portableSetDone", "restartNeeded": false, "error": e })
        }
        None => serde_json::json!({ "t": "portableSetDone", "restartNeeded": true }),
    }
    .to_string()
}

/// 内存占用回包（关于对话框）：字节单位（host = 主进程，web = webhost 子进程合计）。
/// error 存在 = 快照整体失败（前端数字区显示 --）；单进程读失败已按 0 跳过
pub(crate) fn outbound_mem_info(
    host_ws: u64,
    host_priv: u64,
    web_ws: u64,
    web_priv: u64,
    web_proc_count: u32,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => serde_json::json!({ "t": "memInfoResult", "error": e }),
        None => serde_json::json!({
            "t": "memInfoResult", "hostWS": host_ws, "hostPriv": host_priv,
            "webWS": web_ws, "webPriv": web_priv, "webProcCount": web_proc_count,
        }),
    }
    .to_string()
}

/// 工作集修剪结果（关于对话框）：released/failed = 成功/失败进程数；
/// 部分失败不算整体错误（ok = true，前端按 failedProc 提示）；整体异常= error
pub(crate) fn outbound_mem_release(released: u32, failed: u32, error: Option<&str>) -> String {
    match error {
        Some(e) => serde_json::json!({
            "t": "memReleaseResult", "ok": false, "releasedProc": released,
            "failedProc": failed, "error": e,
        }),
        None => serde_json::json!({
            "t": "memReleaseResult", "ok": true, "releasedProc": released, "failedProc": failed,
        }),
    }
    .to_string()
}

/// 工作区根目录选择结果（P4）：path = null 表示用户取消
pub(crate) fn outbound_workspace_root(path: Option<&str>) -> String {
    serde_json::json!({ "t": "workspaceRoot", "path": path }).to_string()
}

/// 目录条目回包（P4 工作区侧栏）：成功无 error 字段；失败 entries 为空数组 + error
pub(crate) fn outbound_workspace_entries(
    path: &str,
    entries: &[crate::host::DirEntryInfo],
    error: Option<&str>,
) -> String {
    let arr: Vec<_> = entries
        .iter()
        .map(|e| serde_json::json!({ "name": e.name, "dir": e.dir, "size": e.size }))
        .collect();
    match error {
        Some(e) => {
            serde_json::json!({ "t": "workspaceEntries", "path": path, "entries": arr, "error": e })
        }
        None => serde_json::json!({ "t": "workspaceEntries", "path": path, "entries": arr }),
    }
    .to_string()
}

/// 通用目录选择结果（P4）：path = null 表示用户取消
pub(crate) fn outbound_folder_picked(path: Option<&str>) -> String {
    serde_json::json!({ "t": "folderPicked", "path": path }).to_string()
}

/// 跨文件查找结果（P4）：成功无 error 字段；results = [{path, hits: [{line, text}]}]
pub(crate) fn outbound_search_in_files(
    results: &[crate::host::FileHits],
    truncated: bool,
    scanned: usize,
    skipped: usize,
    error: Option<&str>,
) -> String {
    let arr: Vec<_> = results
        .iter()
        .map(|f| {
            let hits: Vec<_> = f
                .hits
                .iter()
                .map(|(line, text)| serde_json::json!({ "line": line, "text": text }))
                .collect();
            serde_json::json!({ "path": f.path, "hits": hits })
        })
        .collect();
    match error {
        Some(e) => serde_json::json!({
            "t": "searchInFilesResult", "results": [], "truncated": truncated,
            "scanned": scanned, "skipped": skipped, "error": e,
        }),
        None => serde_json::json!({
            "t": "searchInFilesResult", "results": arr, "truncated": truncated,
            "scanned": scanned, "skipped": skipped,
        }),
    }
    .to_string()
}

/// 跨文件替换结果（P4）：成功无 error 字段；errors = 逐文件失败信息（部分成功语义）
pub(crate) fn outbound_replace_in_files(
    files: usize,
    replacements: usize,
    errors: &[String],
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => serde_json::json!({
            "t": "replaceInFilesResult", "files": files, "replacements": replacements,
            "errors": errors, "error": e,
        }),
        None => serde_json::json!({
            "t": "replaceInFilesResult", "files": files, "replacements": replacements,
            "errors": errors,
        }),
    }
    .to_string()
}

/// 运行外部命令结果（P4）：成功 ok=true；失败附 error
pub(crate) fn outbound_run_command(ok: bool, error: Option<&str>) -> String {
    match error {
        Some(e) => serde_json::json!({ "t": "runCommandResult", "ok": ok, "error": e }),
        None => serde_json::json!({ "t": "runCommandResult", "ok": ok }),
    }
    .to_string()
}

/// 插件列表回包（P-A）：items 为 plugins::list_payload 产出的摘要数组；
/// pluginsDir = 安装目录（管理面板空态指引；None = 数据根不可定位）
pub(crate) fn outbound_plugin_list(items: Vec<Value>, plugins_dir: Option<&str>) -> String {
    serde_json::json!({ "t": "pluginListResult", "plugins": items, "pluginsDir": plugins_dir })
        .to_string()
}

/// 插件启用/禁用结果（P-A）：成功无 error 字段
pub(crate) fn outbound_plugin_set_enabled(ok: bool, error: Option<&str>) -> String {
    match error {
        Some(e) => serde_json::json!({ "t": "pluginSetEnabledResult", "ok": ok, "error": e }),
        None => serde_json::json!({ "t": "pluginSetEnabledResult", "ok": ok }),
    }
    .to_string()
}

/// 插件卸载结果（P-A）：成功无 error 字段
pub(crate) fn outbound_plugin_uninstall(ok: bool, error: Option<&str>) -> String {
    match error {
        Some(e) => serde_json::json!({ "t": "pluginUninstallResult", "ok": ok, "error": e }),
        None => serde_json::json!({ "t": "pluginUninstallResult", "ok": ok }),
    }
    .to_string()
}

/* ---------- 会议纪要（M1：4 出站） ---------- */

pub(crate) fn outbound_meeting_create_result(
    meeting_id: Option<&str>,
    dir: Option<&str>,
    phase: Option<&str>,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => serde_json::json!({ "t": "meetingCreateResult", "ok": false, "error": e }),
        None => serde_json::json!({
            "t": "meetingCreateResult", "ok": true,
            "meetingId": meeting_id, "dir": dir, "phase": phase,
        }),
    }
    .to_string()
}

/// 会话动作结果（pause/resume/stop/cancel/notes/recordOn/recordOff 共用回包）：
/// action = 动作名；state/seconds 随包携带（前端据此对账本地计时）
pub(crate) fn outbound_meeting_action_result(
    action: &str,
    state: &str,
    seconds: i64,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => serde_json::json!({
            "t": "meetingActionResult", "action": action, "ok": false,
            "state": state, "seconds": seconds, "error": e,
        }),
        None => serde_json::json!({
            "t": "meetingActionResult", "action": action, "ok": true,
            "state": state, "seconds": seconds,
        }),
    }
    .to_string()
}

/// 完整录音合并回包（meetingAudioMerge）：meetingId 防旧会话迟到包串扰；
/// ok=true 时前端可直接走 meeting-audio/recording-full.wav 回放通道
pub(crate) fn outbound_meeting_audio_merge_result(meeting_id: &str, error: Option<&str>) -> String {
    match error {
        Some(e) => serde_json::json!({
            "t": "meetingAudioMergeResult", "meetingId": meeting_id, "ok": false, "error": e,
        }),
        None => serde_json::json!({
            "t": "meetingAudioMergeResult", "meetingId": meeting_id, "ok": true,
        }),
    }
    .to_string()
}

/// 状态查询回包（meetingStatus；事件丢失兜底轮询的对账源）。
/// localEngine = 本地转写引擎状态 {bundled, running}（设置面板状态行 / 会议模式诊断）
pub(crate) fn outbound_meeting_status_result(
    state: &str,
    seconds: i64,
    chunks_done: u32,
    chunks_total: u32,
    last_transcript: Option<&str>,
    transcripts: &Value,
    participants: &Value,
    created_at: i64,
    recordings: &Value,
    local_engine: &Value,
    llm_ready: bool,
) -> String {
    serde_json::json!({
        "t": "meetingStatusResult", "state": state, "seconds": seconds,
        "chunksDone": chunks_done, "chunksTotal": chunks_total,
        "lastTranscript": last_transcript,
        "transcripts": transcripts,
        "participants": participants, "createdAt": created_at, "recordings": recordings,
        "localEngine": local_engine,
        "llmConfigured": llm_ready,
    })
    .to_string()
}

/// 纪要生成结果（meetingSummarize 回包）：成功 markdown = 纪要全文 + path = 落盘路径；
/// 失败 error（LLM 未配置/请求失败，前端展示错误 + 重试）
pub(crate) fn outbound_meeting_summary_result(
    meeting_id: &str,
    markdown: Option<&str>,
    path: Option<&str>,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => serde_json::json!({ "t": "meetingSummaryResult", "meetingId": meeting_id, "ok": false, "error": e }),
        None => serde_json::json!({
            "t": "meetingSummaryResult", "meetingId": meeting_id, "ok": true,
            "markdown": markdown, "path": path,
        }),
    }
    .to_string()
}

pub(crate) fn outbound_meeting_storage_migrate_result(
    report: &crate::meeting::MigrationReport,
) -> String {
    let sources: Vec<Value> = report
        .sources
        .iter()
        .map(|item| {
            serde_json::json!({
                "source": item.source.to_string_lossy(),
                "copied": item.copied,
                "verified": item.verified,
                "deleted": item.deleted,
                "error": item.error,
            })
        })
        .collect();
    let retryable = report
        .sources
        .iter()
        .any(|item| item.error.is_some() || !item.deleted);
    serde_json::json!({
        "t": "meetingStorageMigrateResult",
        "ok": !retryable,
        "retryable": retryable,
        "sources": sources,
    })
    .to_string()
}

/// 会议历史列表（M4 后迭代）：sessions 按最新优先全阶段数组
pub(crate) fn outbound_meeting_list_result(sessions: &Value) -> String {
    serde_json::json!({ "t": "meetingListResult", "sessions": sessions }).to_string()
}

/// 会议设置回包/广播（Get 回包与 Set 成功后全量广播同形状；settings = 完整子树 JSON）
pub(crate) fn outbound_meeting_settings_result(settings: &Value) -> String {
    serde_json::json!({ "t": "meetingSettingsResult", "settings": settings }).to_string()
}

/// 参会人档案回包/广播（profiles = [{name,organization,title,contact}] JSON 数组）
pub(crate) fn outbound_meeting_profiles_result(profiles: &Value) -> String {
    serde_json::json!({ "t": "meetingProfilesResult", "profiles": profiles }).to_string()
}

/// 会议检索回包（与前端 MeetingSearchResultMessage 镜像）：统一形状，
/// degraded=true 表示宿主检索能力不可用已降级（前端回退本地扫描并提示）；
/// items 条目形状见 ui/bridge/protocol.ts MeetingSearchItem。
pub(crate) fn outbound_meeting_search_result(
    query: &str,
    mode: MeetingSearchMode,
    items: &Value,
    degraded: bool,
    error: Option<&str>,
) -> String {
    let mut reply = serde_json::json!({
        "t": "meetingSearchResult",
        "query": query,
        "mode": mode.as_str(),
        "items": items,
        "degraded": degraded,
    });
    if let Some(error) = error {
        reply["error"] = serde_json::Value::String(error.to_string());
    }
    reply.to_string()
}

/// 打开会话结果（历史进入）：成功带会话快照（转写/笔记/纪要全文一次下发），
/// 失败 error（前端回列表并提示）
pub(crate) fn outbound_meeting_open_result(
    meeting_id: &str,
    dir: &str,
    phase: &str,
    seconds: i64,
    notes: &str,
    minutes: Option<&str>,
    transcripts: &Value,
    participants: &Value,
    created_at: i64,
    recordings: &Value,
    error: Option<&str>,
) -> String {
    match error {
        Some(e) => serde_json::json!({ "t": "meetingOpenResult", "ok": false, "error": e }),
        None => serde_json::json!({
            "t": "meetingOpenResult", "ok": true,
            "meetingId": meeting_id, "dir": dir, "phase": phase, "seconds": seconds,
            "notes": notes, "minutes": minutes, "transcripts": transcripts,
            "participants": participants, "createdAt": created_at, "recordings": recordings,
        }),
    }
    .to_string()
}

/// 宿主事件推送（单向）：seq 会话内单调递增防乱序；
/// kind ∈ stateChanged（M1）/ chunkDone·transcript·llmDone·error（M2+）
pub(crate) fn outbound_meeting_event(seq: u64, kind: &str, payload: Value) -> String {
    serde_json::json!({ "t": "meetingEvent", "seq": seq, "kind": kind, "payload": payload })
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meeting_storage_migration_command_and_per_source_result_shape() {
        assert!(matches!(
            handle(parse_inbound(r#"{"t":"meetingStorageMigrate"}"#).unwrap()),
            HostAction::MeetingStorageMigrate
        ));
        let report = crate::meeting::MigrationReport {
            sources: vec![crate::meeting::MigrationSourceResult {
                source: std::path::PathBuf::from(r"D:\old"),
                copied: true,
                verified: true,
                deleted: false,
                error: Some("directory busy".into()),
            }],
        };
        let value: Value =
            serde_json::from_str(&outbound_meeting_storage_migrate_result(&report)).unwrap();
        assert_eq!(value["t"], "meetingStorageMigrateResult");
        assert_eq!(value["ok"], false);
        assert_eq!(value["retryable"], true);
        assert_eq!(value["sources"][0]["source"], r"D:\old");
        assert_eq!(value["sources"][0]["copied"], true);
        assert_eq!(value["sources"][0]["verified"], true);
        assert_eq!(value["sources"][0]["deleted"], false);
        assert_eq!(value["sources"][0]["error"], "directory busy");
    }

    #[test]
    fn parses_draft_meeting_commands_and_profiles() {
        let raw = r#"{"t":"meetingCreateDraft","project":"项目","title":"周会","participants":[{"name":"张三","organization":"研发部","title":"经理","contact":"138"}]}"#;
        assert!(matches!(
            parse_inbound(raw).unwrap(),
            Inbound::MeetingCreateDraft { ref project, ref title, ref participants }
                if project == "项目" && title == "周会" && participants.len() == 1
                    && participants[0].name == "张三" && participants[0].organization == "研发部"
        ));
        assert!(matches!(
            handle(parse_inbound(r#"{"t":"meetingStartDraft","meetingId":"m1"}"#).unwrap()),
            HostAction::MeetingStartDraft { ref meeting_id } if meeting_id == "m1"
        ));
        assert!(matches!(
            handle(parse_inbound(r#"{"t":"meetingUpdateParticipants","meetingId":"m1","participants":[]}"#).unwrap()),
            HostAction::MeetingUpdateParticipants { ref meeting_id, ref participants }
                if meeting_id == "m1" && participants.is_empty()
        ));
    }

    #[test]
    fn draft_meeting_commands_reject_invalid_or_oversized_fields() {
        assert!(
            parse_inbound(
                r#"{"t":"meetingCreateDraft","project":"p","title":"   ","participants":[]}"#
            )
            .is_err()
        );
        assert!(
            parse_inbound(
                r#"{"t":"meetingCreateDraft","project":"p","title":"x","participants":["legacy"]}"#
            )
            .is_err()
        );
        assert!(parse_inbound(r#"{"t":"meetingCreateDraft","project":"p","title":"x","participants":[{"name":""}]}"#).is_err());
        assert!(
            parse_inbound(&format!(
                r#"{{"t":"meetingCreateDraft","project":"p","title":"{}","participants":[]}}"#,
                "x".repeat(257)
            ))
            .is_err()
        );
        assert!(
            parse_inbound(&format!(
                r#"{{"t":"meetingStartDraft","meetingId":"{}"}}"#,
                "x".repeat(129)
            ))
            .is_err()
        );
        assert!(parse_inbound(&format!(r#"{{"t":"meetingUpdateParticipants","meetingId":"m1","participants":[{{"name":"n","contact":"{}"}}]}}"#, "x".repeat(257))).is_err());
        let too_many = (0..129)
            .map(|n| serde_json::json!({"name": format!("p{n}")}))
            .collect::<Vec<_>>();
        assert!(parse_inbound(&serde_json::json!({"t":"meetingCreateDraft","project":"p","title":"x","participants":too_many}).to_string()).is_err());
    }

    #[test]
    fn meeting_create_result_shape() {
        let value: Value = serde_json::from_str(&outbound_meeting_create_result(
            Some("m1"),
            Some("C:/m1"),
            Some("draft"),
            None,
        ))
        .unwrap();
        assert_eq!(
            value,
            serde_json::json!({"t":"meetingCreateResult","ok":true,"meetingId":"m1","dir":"C:/m1","phase":"draft"})
        );
    }

    #[test]
    fn parses_all_p0_types() {
        assert!(matches!(
            parse_inbound(r#"{"t":"ready"}"#).unwrap(),
            Inbound::Ready
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"windowMin"}"#).unwrap(),
            Inbound::WindowMin
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"windowDrag"}"#).unwrap(),
            Inbound::WindowDrag
        ));
    }

    #[test]
    fn rejects_unknown_and_malformed() {
        assert!(parse_inbound(r#"{"t":"hack"}"#).is_err());
        assert!(parse_inbound("not json").is_err());
        assert!(parse_inbound(r#"{}"#).is_err());
    }

    #[test]
    fn handle_maps_to_actions() {
        assert!(matches!(handle(Inbound::Ready), HostAction::Init));
        assert!(matches!(
            handle(Inbound::WindowClose),
            HostAction::WindowClose
        ));
    }

    #[test]
    fn outbound_json_shapes() {
        assert_eq!(outbound_init(), r#"{"t":"init","ok":true}"#);
    }

    #[test]
    fn parses_p1_file_messages() {
        // fileOpen 无 path（宿主弹对话框）
        assert!(matches!(
            parse_inbound(r#"{"t":"fileOpen"}"#).unwrap(),
            Inbound::FileOpen { path: None }
        ));
        // fileOpen 带 path
        match parse_inbound(r#"{"t":"fileOpen","path":"C:/a.md"}"#).unwrap() {
            Inbound::FileOpen { path: Some(p) } => assert_eq!(p, "C:/a.md"),
            _ => panic!("fileOpen 解析错误"),
        }
        // fileSave 完整 + 可选 encoding（force/bom 缺省 None/false）
        match parse_inbound(r#"{"t":"fileSave","path":"C:/a.md","text":"x"}"#).unwrap() {
            Inbound::FileSave {
                path,
                text,
                encoding,
                force,
                bom,
            } => {
                assert_eq!(path, "C:/a.md");
                assert_eq!(text, "x");
                assert!(encoding.is_none());
                assert!(!force);
                assert!(bom.is_none());
            }
            _ => panic!("fileSave 解析错误"),
        }
        assert!(matches!(
            parse_inbound(r#"{"t":"fileSave","path":"C:/a","text":"x","encoding":"GBK"}"#).unwrap(),
            Inbound::FileSave { encoding: Some(ref e), force: false, .. } if e == "GBK"
        ));
        // fileSave force=true（文件丢失确认后重建）
        assert!(matches!(
            parse_inbound(r#"{"t":"fileSave","path":"C:/a","text":"x","force":true}"#).unwrap(),
            Inbound::FileSave { force: true, .. }
        ));
        // fileSave bom 显式位（BOM 菜单切换后保存）
        assert!(matches!(
            parse_inbound(r#"{"t":"fileSave","path":"C:/a","text":"x","bom":true}"#).unwrap(),
            Inbound::FileSave { bom: Some(true), .. }
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"fileSaveAs","text":"x","bom":false}"#).unwrap(),
            Inbound::FileSaveAs { bom: Some(false), .. }
        ));
        // fileReinterpret（编码转换「以…重读」）：path + encoding 双必填
        assert!(matches!(
            parse_inbound(r#"{"t":"fileReinterpret","path":"C:/a.md","encoding":"GBK"}"#).unwrap(),
            Inbound::FileReinterpret { ref path, ref encoding } if path == "C:/a.md" && encoding == "GBK"
        ));
        // fileReinterpret 缺字段拒绝
        assert!(parse_inbound(r#"{"t":"fileReinterpret","path":"C:/a.md"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"fileReinterpret","encoding":"GBK"}"#).is_err());
        // fileSave 缺字段拒绝
        assert!(parse_inbound(r#"{"t":"fileSave","path":"C:/a"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"fileSaveAs"}"#).is_err());
    }

    #[test]
    fn parses_p1_settings_and_recent() {
        assert!(matches!(
            parse_inbound(r#"{"t":"settingsGet"}"#).unwrap(),
            Inbound::SettingsGet
        ));
        match parse_inbound(r#"{"t":"settingsPut","editor":{"fontSize":14}}"#).unwrap() {
            Inbound::SettingsPut { editor } => assert_eq!(editor["fontSize"], 14),
            _ => panic!("settingsPut 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"settingsPut"}"#).is_err());
        assert!(matches!(
            parse_inbound(r#"{"t":"recentFiles"}"#).unwrap(),
            Inbound::RecentFiles
        ));
    }

    #[test]
    fn parses_p2_session_save() {
        // 完整载荷：已保存标签 + 未保存标签（path=null）
        match parse_inbound(
            r#"{"t":"sessionSave","tabs":[{"path":"C:/a.md","text":"内容","encoding":"UTF-8","format":"Markdown","dirty":true},{"path":null,"text":"草稿","encoding":"GBK","format":"纯文本","dirty":true}],"active":1}"#,
        ).unwrap() {
            Inbound::SessionSave { tabs, active } => {
                assert_eq!(active, 1);
                assert_eq!(tabs.as_array().map(Vec::len), Some(2));
                assert_eq!(tabs[0]["path"], "C:/a.md");
                assert_eq!(tabs[1]["path"], Value::Null);
            }
            _ => panic!("sessionSave 解析错误"),
        }
        // active 缺省回 0；tabs 缺失/非数组拒绝
        match parse_inbound(r#"{"t":"sessionSave","tabs":[]}"#).unwrap() {
            Inbound::SessionSave { tabs, active } => {
                assert_eq!(active, 0);
                assert!(tabs.as_array().unwrap().is_empty());
            }
            _ => panic!("sessionSave 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"sessionSave"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"sessionSave","tabs":"x","active":0}"#).is_err());
    }

    #[test]
    fn outbound_p2_session_restore_shape() {
        // null 会话：session 字段为 null（前端据此跳过等待）
        let v: Value = serde_json::from_str(&outbound_session_restore(None)).unwrap();
        assert_eq!(v["t"], "sessionRestore");
        assert!(v["session"].is_null());
        // 有会话：原样透传
        let s = serde_json::json!({
            "tabs": [{ "path": "C:/a.md", "text": "x", "encoding": "UTF-8", "format": "Markdown", "dirty": true }],
            "active": 0,
        });
        let v: Value = serde_json::from_str(&outbound_session_restore(Some(&s))).unwrap();
        assert_eq!(v["session"]["tabs"][0]["path"], "C:/a.md");
        assert_eq!(v["session"]["active"], 0);
    }

    #[test]
    fn parses_format_text_req() {
        // 合法：reqId 正整数 + 白名单组合
        match parse_inbound(
            r#"{"t":"formatTextReq","reqId":1,"format":"sql","action":"format","text":"select 1"}"#,
        )
        .unwrap()
        {
            Inbound::FormatTextReq {
                req_id,
                format: ref f,
                action: ref a,
                text: ref t,
            } => {
                assert_eq!(req_id, 1);
                assert_eq!(f, "sql");
                assert_eq!(a, "format");
                assert_eq!(t, "select 1");
            }
            _ => panic!("formatTextReq 解析错误"),
        }
        // sql/markdown/xml format 合法；json minify 合法
        assert!(matches!(
            parse_inbound(r##"{"t":"formatTextReq","reqId":2,"format":"markdown","action":"format","text":"# t"}"##).unwrap(),
            Inbound::FormatTextReq { format: ref f, .. } if f == "markdown"
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"formatTextReq","reqId":3,"format":"xml","action":"format","text":"<a/>"}"#).unwrap(),
            Inbound::FormatTextReq { format: ref f, .. } if f == "xml"
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"formatTextReq","reqId":4,"format":"json","action":"minify","text":"{}"}"#).unwrap(),
            Inbound::FormatTextReq { action: ref a, .. } if a == "minify"
        ));
        // reqId 缺失 / 非正数拒绝
        assert!(
            parse_inbound(r#"{"t":"formatTextReq","format":"json","action":"format","text":"{}"}"#)
                .is_err()
        );
        assert!(
            parse_inbound(
                r#"{"t":"formatTextReq","reqId":0,"format":"json","action":"format","text":"{}"}"#
            )
            .is_err()
        );
        // 旧消息名不再受理
        assert!(
            parse_inbound(r#"{"t":"formatText","format":"json","action":"format","text":"{}"}"#)
                .is_err()
        );
        // 未知 format / action 拒绝
        assert!(
            parse_inbound(
                r#"{"t":"formatTextReq","reqId":5,"format":"yaml","action":"format","text":"x"}"#
            )
            .is_err()
        );
        assert!(
            parse_inbound(
                r#"{"t":"formatTextReq","reqId":6,"format":"json","action":"pretty","text":"{}"}"#
            )
            .is_err()
        );
        // minify 仅 json：sql/markdown/xml 拒绝
        assert!(
            parse_inbound(
                r#"{"t":"formatTextReq","reqId":7,"format":"sql","action":"minify","text":"x"}"#
            )
            .is_err()
        );
        assert!(parse_inbound(r#"{"t":"formatTextReq","reqId":8,"format":"markdown","action":"minify","text":"x"}"#).is_err());
        assert!(
            parse_inbound(
                r#"{"t":"formatTextReq","reqId":9,"format":"xml","action":"minify","text":"x"}"#
            )
            .is_err()
        );
        // escape/unescape（P4 右键菜单 JSON 组）：json 合法，非 json 拒绝
        assert!(matches!(
            parse_inbound(r#"{"t":"formatTextReq","reqId":10,"format":"json","action":"escape","text":"{}"}"#).unwrap(),
            Inbound::FormatTextReq { action: ref a, .. } if a == "escape"
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"formatTextReq","reqId":11,"format":"json","action":"unescape","text":"\"{}\""}"#).unwrap(),
            Inbound::FormatTextReq { action: ref a, .. } if a == "unescape"
        ));
        assert!(
            parse_inbound(
                r#"{"t":"formatTextReq","reqId":12,"format":"sql","action":"escape","text":"x"}"#
            )
            .is_err()
        );
        assert!(
            parse_inbound(
                r#"{"t":"formatTextReq","reqId":13,"format":"xml","action":"unescape","text":"x"}"#
            )
            .is_err()
        );
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::FormatTextReq { req_id: 14, format: "sql".into(), action: "format".into(), text: "select 1".into() }),
            HostAction::FormatTextReq { req_id, format: ref f, action: ref a, text: ref t }
                if req_id == 14 && f == "sql" && a == "format" && t == "select 1"
        ));
    }

    #[test]
    fn outbound_format_resp_shape() {
        // 成功：无 error 字段
        let v: Value =
            serde_json::from_str(&outbound_format_resp(7, "{\n  \"a\": 1\n}", None)).unwrap();
        assert_eq!(v["t"], "formatTextResp");
        assert_eq!(v["reqId"], 7);
        assert_eq!(v["text"], "{\n  \"a\": 1\n}");
        assert!(v.get("error").is_none(), "成功回包不应有 error 字段");
        // 失败：error 非空、text 为空串
        let v: Value =
            serde_json::from_str(&outbound_format_resp(8, "", Some("JSON 语法错误: x"))).unwrap();
        assert_eq!(v["error"], "JSON 语法错误: x");
        assert_eq!(v["text"], "");
    }

    #[test]
    fn parses_p3_read_image() {
        // 完整载荷
        match parse_inbound(r#"{"t":"readImage","path":"C:/dir/img.png"}"#).unwrap() {
            Inbound::ReadImage { path } => assert_eq!(path, "C:/dir/img.png"),
            _ => panic!("readImage 解析错误"),
        }
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::ReadImage { path: "C:/i.png".into() }),
            HostAction::ReadImage(p) if p == "C:/i.png"
        ));
        // 缺 path 拒绝
        assert!(parse_inbound(r#"{"t":"readImage"}"#).is_err());
        // 路径穿越拒绝（正/反斜杠、嵌套形式；与资源拦截的 contains("..") 同策略）
        assert!(parse_inbound(r#"{"t":"readImage","path":"../x.png"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"readImage","path":"a/../../x.png"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"readImage","path":"..\\x.png"}"#).is_err());
    }

    #[test]
    fn outbound_p3_image_data_shape() {
        // 成功：无 error 字段
        let v: Value = serde_json::from_str(&outbound_image_data(
            "C:/i.png",
            "data:image/png;base64,aGVsbG8=",
            None,
        ))
        .unwrap();
        assert_eq!(v["t"], "imageData");
        assert_eq!(v["path"], "C:/i.png");
        assert_eq!(v["dataUrl"], "data:image/png;base64,aGVsbG8=");
        assert!(v.get("error").is_none(), "成功回包不应有 error 字段");
        // 失败：error 非空、dataUrl 为空串
        let v: Value = serde_json::from_str(&outbound_image_data(
            "C:/i.png",
            "",
            Some("不支持的图片格式"),
        ))
        .unwrap();
        assert_eq!(v["error"], "不支持的图片格式");
        assert_eq!(v["dataUrl"], "");
    }

    #[test]
    fn parses_p3_image_paste() {
        // 完整载荷；mdPath 为 null = 未保存标签（宿主回 imagePasteFailed 提示先保存）
        match parse_inbound(r#"{"t":"imagePaste","dataBase64":"aGVsbG8=","mdPath":"C:/dir/a.md"}"#)
            .unwrap()
        {
            Inbound::ImagePaste {
                data_base64,
                md_path,
            } => {
                assert_eq!(data_base64, "aGVsbG8=");
                assert_eq!(md_path.as_deref(), Some("C:/dir/a.md"));
            }
            _ => panic!("imagePaste 解析错误"),
        }
        assert!(matches!(
            parse_inbound(r#"{"t":"imagePaste","dataBase64":"aGVsbG8=","mdPath":null}"#).unwrap(),
            Inbound::ImagePaste { md_path: None, .. }
        ));
        // mdPath 缺省亦视作未保存标签
        assert!(matches!(
            parse_inbound(r#"{"t":"imagePaste","dataBase64":"aGVsbG8="}"#).unwrap(),
            Inbound::ImagePaste { md_path: None, .. }
        ));
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::ImagePaste { data_base64: "aGVsbG8=".into(), md_path: Some("C:/a.md".into()) }),
            HostAction::ImagePaste { data_base64: ref d, md_path: ref m }
                if d == "aGVsbG8=" && m.as_deref() == Some("C:/a.md")
        ));
        // 缺字段拒绝
        assert!(parse_inbound(r#"{"t":"imagePaste","mdPath":"C:/a.md"}"#).is_err());
        // base64 校验失败拒绝：空串 / 非法字符 / 未补齐 / 填充超限
        assert!(parse_inbound(r#"{"t":"imagePaste","dataBase64":"","mdPath":"C:/a.md"}"#).is_err());
        assert!(
            parse_inbound(r#"{"t":"imagePaste","dataBase64":"aGVs!G8=","mdPath":"C:/a.md"}"#)
                .is_err()
        );
        assert!(
            parse_inbound(r#"{"t":"imagePaste","dataBase64":"aGVsbG8","mdPath":"C:/a.md"}"#)
                .is_err()
        );
        assert!(
            parse_inbound(r#"{"t":"imagePaste","dataBase64":"AAAA====","mdPath":"C:/a.md"}"#)
                .is_err()
        );
    }

    #[test]
    fn outbound_p3_image_paste_shapes() {
        let v: Value =
            serde_json::from_str(&outbound_image_pasted("assets/截图-20260830-153042.png"))
                .unwrap();
        assert_eq!(v["t"], "imagePasted");
        assert_eq!(v["path"], "assets/截图-20260830-153042.png");
        assert!(v.get("error").is_none());

        let v: Value =
            serde_json::from_str(&outbound_image_paste_failed("请先保存文件，再粘贴截图")).unwrap();
        assert_eq!(v["t"], "imagePasteFailed");
        assert_eq!(v["error"], "请先保存文件，再粘贴截图");
        assert!(v.get("path").is_none());
    }

    #[test]
    fn parses_p3_task5_backup_messages() {
        // backupSave：完整载荷（多条）/ 空数组合法（无脏标签的 tick）
        match parse_inbound(
            r#"{"t":"backupSave","tabs":[{"path":"C:/a.md","text":"内容1"},{"path":"C:/b.sql","text":"内容2"}]}"#,
        ).unwrap() {
            Inbound::BackupSave { tabs } => {
                assert_eq!(tabs.len(), 2);
                assert_eq!(tabs[0].path, "C:/a.md");
                assert_eq!(tabs[1].text, "内容2");
            }
            _ => panic!("backupSave 解析错误"),
        }
        assert!(matches!(
            parse_inbound(r#"{"t":"backupSave","tabs":[]}"#).unwrap(),
            Inbound::BackupSave { tabs } if tabs.is_empty()
        ));
        // 缺 tabs / 条目缺字段拒绝
        assert!(parse_inbound(r#"{"t":"backupSave"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"backupSave","tabs":[{"path":"C:/a"}]}"#).is_err());
        assert!(parse_inbound(r#"{"t":"backupSave","tabs":"x"}"#).is_err());
        // readBackup：缺 path 拒绝
        match parse_inbound(r#"{"t":"readBackup","path":"C:/a.md"}"#).unwrap() {
            Inbound::ReadBackup { path } => assert_eq!(path, "C:/a.md"),
            _ => panic!("readBackup 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"readBackup"}"#).is_err());
        // clearBackups 无载荷
        assert!(matches!(
            parse_inbound(r#"{"t":"clearBackups"}"#).unwrap(),
            Inbound::ClearBackups
        ));
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::ReadBackup { path: "C:/a.md".into() }),
            HostAction::ReadBackup(p) if p == "C:/a.md"
        ));
    }

    #[test]
    fn outbound_p3_task5_backup_shapes() {
        // recoveryCandidates：files 数组携带 path + bak
        let v: Value = serde_json::from_str(&outbound_recovery_candidates(&[(
            "C:/a.md".into(),
            "C__a.md-0123abcd.bak".into(),
        )]))
        .unwrap();
        assert_eq!(v["t"], "recoveryCandidates");
        assert_eq!(v["files"][0]["path"], "C:/a.md");
        assert_eq!(v["files"][0]["bak"], "C__a.md-0123abcd.bak");
        // backupContent：成功无 error 字段；失败 error 非空、text 为空串
        let v: Value =
            serde_json::from_str(&outbound_backup_content("C:/a.md", "恢复文本", None)).unwrap();
        assert_eq!(v["t"], "backupContent");
        assert_eq!(v["text"], "恢复文本");
        assert!(v.get("error").is_none(), "成功回包不应有 error 字段");
        let v: Value = serde_json::from_str(&outbound_backup_content(
            "C:/a.md",
            "",
            Some("未找到该文件的备份"),
        ))
        .unwrap();
        assert_eq!(v["error"], "未找到该文件的备份");
        assert_eq!(v["text"], "");
    }

    #[test]
    fn parses_p3_task6_large_file_messages() {
        // readLines：完整载荷（encoding 可选）
        match parse_inbound(
            r#"{"t":"readLines","path":"C:/big.log","encoding":"GBK","startLine":101,"count":500}"#,
        )
        .unwrap()
        {
            Inbound::ReadLines {
                path,
                encoding,
                start_line,
                count,
            } => {
                assert_eq!(path, "C:/big.log");
                assert_eq!(encoding.as_deref(), Some("GBK"));
                assert_eq!(start_line, 101);
                assert_eq!(count, 500);
            }
            _ => panic!("readLines 解析错误"),
        }
        // startLine/count < 1 拒绝；缺字段拒绝
        assert!(
            parse_inbound(
                r#"{"t":"readLines","path":"a","encoding":"UTF-8","startLine":0,"count":10}"#
            )
            .is_err()
        );
        assert!(
            parse_inbound(
                r#"{"t":"readLines","path":"a","encoding":"UTF-8","startLine":1,"count":0}"#
            )
            .is_err()
        );
        assert!(parse_inbound(r#"{"t":"readLines","path":"a"}"#).is_err());

        // writeSlice：完整载荷；区间倒置 / 缺字段拒绝
        match parse_inbound(
            r#"{"t":"writeSlice","path":"C:/big.log","encoding":"UTF-8","startLine":100,"endLine":599,"totalLinesBefore":50000,"text":"新内容"}"#,
        ).unwrap() {
            Inbound::WriteSlice { path, start_line, end_line, total_lines_before, text, .. } => {
                assert_eq!(path, "C:/big.log");
                assert_eq!((start_line, end_line, total_lines_before), (100, 599, 50000));
                assert_eq!(text, "新内容");
            }
            _ => panic!("writeSlice 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"writeSlice","path":"a","startLine":5,"endLine":1,"totalLinesBefore":10,"text":"x"}"#).is_err());
        assert!(
            parse_inbound(r#"{"t":"writeSlice","path":"a","startLine":1,"endLine":2,"text":"x"}"#)
                .is_err()
        );

        // searchFile：seq + 条件链（connector null / 合法串；caseSensitive 缺省 false）
        match parse_inbound(
            r#"{"t":"searchFile","seq":7,"path":"C:/big.log","encoding":"UTF-8","conditions":[{"connector":null,"rule":"contains","text":"ERROR","caseSensitive":true},{"connector":"not","rule":"contains","text":"retry"}]}"#,
        ).unwrap() {
            Inbound::SearchFile { seq, path, encoding, conditions } => {
                assert_eq!(seq, 7);
                assert_eq!(path, "C:/big.log");
                assert_eq!(encoding.as_deref(), Some("UTF-8"));
                assert_eq!(conditions.len(), 2);
                assert!(conditions[0].connector.is_none());
                assert!(conditions[0].case_sensitive);
                assert_eq!(conditions[1].connector, Some(Connector::Not));
                assert!(!conditions[1].case_sensitive);
            }
            _ => panic!("searchFile 解析错误"),
        }
        // 空条件 / 非法 rule / 非法 connector / 缺 text / 缺 seq / seq<1 拒绝
        assert!(
            parse_inbound(r#"{"t":"searchFile","path":"a","encoding":"UTF-8","conditions":[]}"#)
                .is_err()
        );
        assert!(parse_inbound(r#"{"t":"searchFile","path":"a","encoding":"UTF-8","conditions":[{"rule":"regex","text":"x"}]}"#).is_err());
        assert!(parse_inbound(r#"{"t":"searchFile","path":"a","encoding":"UTF-8","conditions":[{"rule":"contains","text":"x","connector":"xor"}]}"#).is_err());
        assert!(parse_inbound(r#"{"t":"searchFile","path":"a","encoding":"UTF-8","conditions":[{"rule":"contains"}]}"#).is_err());
        assert!(parse_inbound(r#"{"t":"searchFile","path":"a","encoding":"UTF-8","conditions":[{"rule":"contains","text":"x"}]}"#).is_err());
        assert!(parse_inbound(r#"{"t":"searchFile","seq":0,"path":"a","encoding":"UTF-8","conditions":[{"rule":"contains","text":"x"}]}"#).is_err());
        // searchCancel：无载荷
        assert!(matches!(
            parse_inbound(r#"{"t":"searchCancel"}"#).unwrap(),
            Inbound::SearchCancel
        ));
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::ReadLines {
                path: "C:/b".into(),
                encoding: None,
                start_line: 1,
                count: 10
            }),
            HostAction::ReadLines {
                start_line: 1,
                count: 10,
                ..
            }
        ));
    }

    #[test]
    fn outbound_p3_task6_large_file_shapes() {
        let v: Value =
            serde_json::from_str(&outbound_file_large("C:/big.log", 104857600, "GBK", "Log", false))
                .unwrap();
        assert_eq!(v["t"], "fileLarge");
        assert_eq!(v["path"], "C:/big.log");
        assert_eq!(v["sizeBytes"], 104857600u64);
        assert_eq!(v["encoding"], "GBK");
        assert_eq!(v["format"], "Log");
        assert_eq!(v["bom"], false);

        let v: Value =
            serde_json::from_str(&outbound_lines_read("C:/big.log", 101, 500, 50000, "a\nb"))
                .unwrap();
        assert_eq!(v["t"], "linesRead");
        assert_eq!(v["startLine"], 101);
        assert_eq!(v["count"], 500);
        assert_eq!(v["totalLines"], 50000);
        assert_eq!(v["text"], "a\nb");

        let v: Value = serde_json::from_str(&outbound_search_result(
            "C:/big.log",
            7,
            &[2, 4, 9],
            false,
            true,
        ))
        .unwrap();
        assert_eq!(v["t"], "searchResult");
        assert_eq!(v["seq"], 7);
        assert_eq!(v["lines"].as_array().map(Vec::len), Some(3));
        assert_eq!(v["lines"][0], 2);
        assert_eq!(v["truncated"], false);
        assert_eq!(v["done"], true);

        let v: Value = serde_json::from_str(
            &outbound_search_progress("C:/big.log", 7, 131072, 45, 256_000_000, 300_000_000),
        )
        .unwrap();
        assert_eq!(v["t"], "searchProgress");
        assert_eq!(v["seq"], 7);
        assert_eq!(v["scannedLines"], 131072);
        assert_eq!(v["hits"], 45);
        assert_eq!(v["scannedBytes"], 256_000_000);
        assert_eq!(v["totalBytes"], 300_000_000);

        let v: Value = serde_json::from_str(&outbound_slice_saved("C:/big.log", 49950)).unwrap();
        assert_eq!(v["t"], "sliceSaved");
        assert_eq!(v["path"], "C:/big.log");
        assert_eq!(v["totalLines"], 49950);
    }

    #[test]
    fn parses_p3_task7_cache_messages() {
        // cacheInfo / cacheBrowse / cacheClean 无载荷
        assert!(matches!(
            parse_inbound(r#"{"t":"cacheInfo"}"#).unwrap(),
            Inbound::CacheInfo
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"cacheBrowse"}"#).unwrap(),
            Inbound::CacheBrowse
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"cacheClean"}"#).unwrap(),
            Inbound::CacheClean
        ));
        // cacheSetUdf：完整 / 空白拒绝 / 缺 path 拒绝
        match parse_inbound(r#"{"t":"cacheSetUdf","path":"D:\\CrabPadCache"}"#).unwrap() {
            Inbound::CacheSetUdf { path } => assert_eq!(path, "D:\\CrabPadCache"),
            _ => panic!("cacheSetUdf 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"cacheSetUdf","path":"  "}"#).is_err());
        assert!(parse_inbound(r#"{"t":"cacheSetUdf"}"#).is_err());
        // portableSet：布尔必填，非布尔拒绝
        match parse_inbound(r#"{"t":"portableSet","enabled":true}"#).unwrap() {
            Inbound::PortableSet { enabled } => assert!(enabled),
            _ => panic!("portableSet 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"portableSet"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"portableSet","enabled":"yes"}"#).is_err());
        // handle 映射透传
        assert!(matches!(handle(Inbound::CacheInfo), HostAction::CacheInfo));
        assert!(matches!(
            handle(Inbound::CacheSetUdf { path: "D:\\c".into() }),
            HostAction::CacheSetUdf(p) if p == "D:\\c"
        ));
        assert!(matches!(
            handle(Inbound::PortableSet { enabled: false }),
            HostAction::PortableSet(false)
        ));
    }

    #[test]
    fn outbound_p3_task7_cache_shapes() {
        // cacheInfoResult：四字段齐全，udfPath null = 默认
        let v: Value = serde_json::from_str(&outbound_cache_info(None, -1, true, false)).unwrap();
        assert_eq!(v["t"], "cacheInfoResult");
        assert!(v["udfPath"].is_null());
        assert_eq!(v["sizeBytes"], -1);
        assert_eq!(v["portable"], true);
        assert_eq!(v["restartNeeded"], false);
        let v: Value =
            serde_json::from_str(&outbound_cache_info(Some("D:\\c"), 4096, false, true)).unwrap();
        assert_eq!(v["udfPath"], "D:\\c");
        assert_eq!(v["restartNeeded"], true);

        // cacheSetDone：成功无 error；失败 restartNeeded=false + error
        let v: Value = serde_json::from_str(&outbound_cache_set_done(None)).unwrap();
        assert_eq!(v["t"], "cacheSetDone");
        assert_eq!(v["restartNeeded"], true);
        assert!(v.get("error").is_none(), "成功回包不应有 error 字段");
        let v: Value =
            serde_json::from_str(&outbound_cache_set_done(Some("目录不可写: 拒绝访问"))).unwrap();
        assert_eq!(v["restartNeeded"], false);
        assert_eq!(v["error"], "目录不可写: 拒绝访问");

        // cachePicked：path / null（取消）
        let v: Value = serde_json::from_str(&outbound_cache_picked(Some("E:\\Cache"))).unwrap();
        assert_eq!(v["t"], "cachePicked");
        assert_eq!(v["path"], "E:\\Cache");
        let v: Value = serde_json::from_str(&outbound_cache_picked(None)).unwrap();
        assert!(v["path"].is_null());

        // cacheCleanScheduled：无字段
        let v: Value = serde_json::from_str(&outbound_cache_clean_scheduled()).unwrap();
        assert_eq!(v["t"], "cacheCleanScheduled");
        assert_eq!(v.as_object().map(|m| m.len()), Some(1));

        // portableSetDone：同 cacheSetDone 形态
        let v: Value = serde_json::from_str(&outbound_portable_set_done(None)).unwrap();
        assert_eq!(v["t"], "portableSetDone");
        assert_eq!(v["restartNeeded"], true);
        let v: Value =
            serde_json::from_str(&outbound_portable_set_done(Some("创建 Data 目录失败"))).unwrap();
        assert_eq!(v["restartNeeded"], false);
        assert_eq!(v["error"], "创建 Data 目录失败");
    }

    #[test]
    fn outbound_p1_shapes() {
        // serde_json 的 json! 输出键序不稳定，一律解析回 Value 比较
        let opened = outbound_file_opened("C:/a.md", "内容", "UTF-8", "markdown", true);
        let v: Value = serde_json::from_str(&opened).unwrap();
        assert_eq!(v["t"], "fileOpened");
        assert_eq!(v["encoding"], "UTF-8");
        assert_eq!(v["format"], "markdown");
        assert_eq!(v["bom"], true);

        let v: Value = serde_json::from_str(&outbound_file_open_cancelled()).unwrap();
        assert_eq!(v["t"], "fileOpenCancelled");

        // fileReopened（按指定编码重读）：形状同 fileOpened，编码 = 目标编码名
        let reopened = outbound_file_reopened("C:/a.md", "内容", "GBK", "markdown", false);
        let v: Value = serde_json::from_str(&reopened).unwrap();
        assert_eq!(v["t"], "fileReopened");
        assert_eq!(v["path"], "C:/a.md");
        assert_eq!(v["text"], "内容");
        assert_eq!(v["encoding"], "GBK");
        assert_eq!(v["format"], "markdown");
        assert_eq!(v["bom"], false);

        let v: Value = serde_json::from_str(&outbound_file_saved("C:/a.md")).unwrap();
        assert_eq!(v["t"], "fileSaved");
        assert_eq!(v["path"], "C:/a.md");

        let v: Value = serde_json::from_str(&outbound_file_save_missing("C:/a.md")).unwrap();
        assert_eq!(v["t"], "fileSaveMissing");
        assert_eq!(v["path"], "C:/a.md");

        let v: Value = serde_json::from_str(&outbound_file_io_error("save", "拒绝访问")).unwrap();
        assert_eq!(v["t"], "fileIOError");
        assert_eq!(v["op"], "save");
        assert_eq!(v["error"], "拒绝访问");

        let v: Value =
            serde_json::from_str(&outbound_recent_files(&["a.md".into(), "b.json".into()]))
                .unwrap();
        assert_eq!(v["files"].as_array().map(Vec::len), Some(2));

        let v: Value = serde_json::from_str(&outbound_settings_loaded(
            &serde_json::json!({"fontSize": 14}),
        ))
        .unwrap();
        assert_eq!(v["editor"]["fontSize"], 14);
    }

    /* ---------- P4：工作区 / 跨文件查找替换 / 运行命令 ---------- */

    #[test]
    fn parses_p4_workspace_messages() {
        // workspaceOpen / pickFolder 无载荷
        assert!(matches!(
            parse_inbound(r#"{"t":"workspaceOpen"}"#).unwrap(),
            Inbound::WorkspaceOpen
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"pickFolder"}"#).unwrap(),
            Inbound::PickFolder
        ));
        // workspaceList：完整 / 空 path 拒绝 / 缺 path 拒绝
        match parse_inbound(r#"{"t":"workspaceList","path":"D:\\proj"}"#).unwrap() {
            Inbound::WorkspaceList { path } => assert_eq!(path, "D:\\proj"),
            _ => panic!("workspaceList 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"workspaceList","path":" "}"#).is_err());
        assert!(parse_inbound(r#"{"t":"workspaceList"}"#).is_err());
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::WorkspaceOpen),
            HostAction::WorkspaceOpen
        ));
        assert!(matches!(
            handle(Inbound::WorkspaceList { path: "D:\\p".into() }),
            HostAction::WorkspaceList(p) if p == "D:\\p"
        ));
    }

    #[test]
    fn parses_recent_workspace_messages() {
        // recentWorkspaces 无载荷
        assert!(matches!(
            parse_inbound(r#"{"t":"recentWorkspaces"}"#).unwrap(),
            Inbound::RecentWorkspaces
        ));
        // workspaceOpenPath：完整 / 空 path 拒绝 / 缺 path 拒绝
        match parse_inbound(r#"{"t":"workspaceOpenPath","path":"D:\\proj"}"#).unwrap() {
            Inbound::WorkspaceOpenPath { path } => assert_eq!(path, "D:\\proj"),
            _ => panic!("workspaceOpenPath 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"workspaceOpenPath","path":" "}"#).is_err());
        assert!(parse_inbound(r#"{"t":"workspaceOpenPath"}"#).is_err());
        // workspaceRemove：完整 / 空 path 拒绝 / 缺 path 拒绝
        match parse_inbound(r#"{"t":"workspaceRemove","path":"D:\\proj"}"#).unwrap() {
            Inbound::WorkspaceRemove { path } => assert_eq!(path, "D:\\proj"),
            _ => panic!("workspaceRemove 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"workspaceRemove","path":" "}"#).is_err());
        assert!(parse_inbound(r#"{"t":"workspaceRemove"}"#).is_err());
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::RecentWorkspaces),
            HostAction::RecentWorkspaces
        ));
        assert!(matches!(
            handle(Inbound::WorkspaceOpenPath { path: "D:\\p".into() }),
            HostAction::WorkspaceOpenPath(p) if p == "D:\\p"
        ));
        assert!(matches!(
            handle(Inbound::WorkspaceRemove { path: "D:\\p".into() }),
            HostAction::WorkspaceRemove(p) if p == "D:\\p"
        ));
        // workspaceAliasSet：完整（alias trim 语义在 settings 层）/ 空 alias = 清除 / 非法载荷拒绝
        match parse_inbound(r#"{"t":"workspaceAliasSet","path":"D:\\proj","alias":" 甲 "}"#)
            .unwrap()
        {
            Inbound::WorkspaceAliasSet { path, alias } => {
                assert_eq!(path, "D:\\proj");
                assert_eq!(alias, " 甲 ");
            }
            _ => panic!("workspaceAliasSet 解析错误"),
        }
        match parse_inbound(r#"{"t":"workspaceAliasSet","path":"D:\\proj","alias":""}"#).unwrap() {
            Inbound::WorkspaceAliasSet { alias, .. } => assert_eq!(alias, ""),
            _ => panic!("workspaceAliasSet 空 alias 应合法"),
        }
        assert!(parse_inbound(r#"{"t":"workspaceAliasSet","path":" ","alias":"x"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"workspaceAliasSet","path":"D:\\p"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"workspaceAliasSet","path":"D:\\p","alias":5}"#).is_err());
        assert!(matches!(
            handle(Inbound::WorkspaceAliasSet { path: "D:\\p".into(), alias: "a".into() }),
            HostAction::WorkspaceAliasSet { path, alias } if path == "D:\\p" && alias == "a"
        ));
    }

    #[test]
    fn outbound_recent_workspaces_shape() {
        let records = vec![
            crate::settings::WorkspaceRecord {
                path: "D:\\a".into(),
                alias: Some("甲".into()),
            },
            crate::settings::WorkspaceRecord {
                path: "D:\\b".into(),
                alias: None,
            },
        ];
        let v: Value = serde_json::from_str(&outbound_recent_workspaces(&records)).unwrap();
        assert_eq!(v["t"], "recentWorkspacesList");
        assert_eq!(v["paths"], serde_json::json!(["D:\\a", "D:\\b"]));
        assert_eq!(v["aliases"], serde_json::json!({ "D:\\a": "甲" }));
        let v: Value = serde_json::from_str(&outbound_recent_workspaces(&[])).unwrap();
        assert_eq!(v["paths"], serde_json::json!([]));
        assert!(v.get("aliases").is_none(), "无别名时省略 aliases 键");
    }

    #[test]
    fn parses_p4_search_in_files() {
        // searchInFiles：完整载荷（filters 缺省 = 空数组、trim 去空）
        match parse_inbound(
            r#"{"t":"searchInFiles","root":"D:\\proj","pattern":"ERROR","caseSensitive":true,"wholeWord":false,"filters":["*.md"," ","*.txt"]}"#,
        )
        .unwrap()
        {
            Inbound::SearchInFiles { root, pattern, case_sensitive, whole_word, filters } => {
                assert_eq!(root, "D:\\proj");
                assert_eq!(pattern, "ERROR");
                assert!(case_sensitive);
                assert!(!whole_word);
                assert_eq!(filters, vec!["*.md", "*.txt"]);
            }
            _ => panic!("searchInFiles 解析错误"),
        }
        // filters 缺省 / null 均为空
        assert!(matches!(
            parse_inbound(r#"{"t":"searchInFiles","root":"D:\\p","pattern":"x"}"#).unwrap(),
            Inbound::SearchInFiles { filters: ref f, .. } if f.is_empty()
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"searchInFiles","root":"D:\\p","pattern":"x","filters":null}"#).unwrap(),
            Inbound::SearchInFiles { filters: ref f, .. } if f.is_empty()
        ));
        // 空 pattern / 空 root / 非字符串数组 filters 拒绝
        assert!(parse_inbound(r#"{"t":"searchInFiles","root":"D:\\p","pattern":""}"#).is_err());
        assert!(parse_inbound(r#"{"t":"searchInFiles","root":"","pattern":"x"}"#).is_err());
        assert!(
            parse_inbound(r#"{"t":"searchInFiles","root":"D:\\p","pattern":"x","filters":"*.md"}"#)
                .is_err()
        );
        assert!(
            parse_inbound(r#"{"t":"searchInFiles","root":"D:\\p","pattern":"x","filters":[1]}"#)
                .is_err()
        );
        // replaceInFiles：replacement 必填
        match parse_inbound(
            r#"{"t":"replaceInFiles","root":"D:\\p","pattern":"a","replacement":"b","caseSensitive":false,"wholeWord":true}"#,
        )
        .unwrap()
        {
            Inbound::ReplaceInFiles { replacement, whole_word, .. } => {
                assert_eq!(replacement, "b");
                assert!(whole_word);
            }
            _ => panic!("replaceInFiles 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"replaceInFiles","root":"D:\\p","pattern":"a"}"#).is_err());
    }

    #[test]
    fn parses_p4_run_command() {
        match parse_inbound(r#"{"t":"runCommand","command":"notepad.exe $(FULL_CURRENT_PATH)"}"#)
            .unwrap()
        {
            Inbound::RunCommand { command } => {
                assert_eq!(command, "notepad.exe $(FULL_CURRENT_PATH)")
            }
            _ => panic!("runCommand 解析错误"),
        }
        // 空白 / 缺 command 拒绝
        assert!(parse_inbound(r#"{"t":"runCommand","command":"  "}"#).is_err());
        assert!(parse_inbound(r#"{"t":"runCommand"}"#).is_err());
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::RunCommand { command: "cmd".into() }),
            HostAction::RunCommand(c) if c == "cmd"
        ));
    }

    #[test]
    fn outbound_p4_shapes() {
        // workspaceRoot / folderPicked：path / null（取消）
        let v: Value = serde_json::from_str(&outbound_workspace_root(Some("D:\\proj"))).unwrap();
        assert_eq!(v["t"], "workspaceRoot");
        assert_eq!(v["path"], "D:\\proj");
        let v: Value = serde_json::from_str(&outbound_workspace_root(None)).unwrap();
        assert!(v["path"].is_null());
        let v: Value = serde_json::from_str(&outbound_folder_picked(Some("D:\\x"))).unwrap();
        assert_eq!(v["t"], "folderPicked");

        // workspaceEntries：条目数组（dir 优先）+ 失败形态
        let entries = vec![
            crate::host::DirEntryInfo {
                name: "src".into(),
                dir: true,
                size: 0,
            },
            crate::host::DirEntryInfo {
                name: "a.md".into(),
                dir: false,
                size: 12,
            },
        ];
        let v: Value =
            serde_json::from_str(&outbound_workspace_entries("D:\\p", &entries, None)).unwrap();
        assert_eq!(v["t"], "workspaceEntries");
        assert_eq!(v["entries"][0]["name"], "src");
        assert_eq!(v["entries"][0]["dir"], true);
        assert_eq!(v["entries"][1]["size"], 12);
        assert!(v.get("error").is_none(), "成功回包不应有 error 字段");
        let v: Value = serde_json::from_str(&outbound_workspace_entries(
            "D:\\p",
            &[],
            Some("无法读取目录"),
        ))
        .unwrap();
        assert_eq!(v["error"], "无法读取目录");

        // searchInFilesResult：results 树 + 统计字段
        let results = vec![crate::host::FileHits {
            path: "D:\\p\\a.md".into(),
            hits: vec![(3, "ERROR here".into()), (7, "another ERROR".into())],
        }];
        let v: Value =
            serde_json::from_str(&outbound_search_in_files(&results, true, 12, 1, None)).unwrap();
        assert_eq!(v["t"], "searchInFilesResult");
        assert_eq!(v["results"][0]["path"], "D:\\p\\a.md");
        assert_eq!(v["results"][0]["hits"][0]["line"], 3);
        assert_eq!(v["results"][0]["hits"][0]["text"], "ERROR here");
        assert_eq!(v["truncated"], true);
        assert_eq!(v["scanned"], 12);
        assert_eq!(v["skipped"], 1);

        // replaceInFilesResult：files/replacements/errors
        let v: Value = serde_json::from_str(&outbound_replace_in_files(3, 9, &[], None)).unwrap();
        assert_eq!(v["t"], "replaceInFilesResult");
        assert_eq!(v["files"], 3);
        assert_eq!(v["replacements"], 9);
        assert_eq!(v["errors"].as_array().map(Vec::len), Some(0));

        // runCommandResult：成功 / 失败
        let v: Value = serde_json::from_str(&outbound_run_command(true, None)).unwrap();
        assert_eq!(v["t"], "runCommandResult");
        assert_eq!(v["ok"], true);
        assert!(v.get("error").is_none());
        let v: Value =
            serde_json::from_str(&outbound_run_command(false, Some("错误码 2"))).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "错误码 2");
    }

    /* ---------- P4：文件对比（diffPick） ---------- */

    #[test]
    fn parses_p4_diff_pick() {
        assert!(matches!(
            parse_inbound(r#"{"t":"diffPick"}"#).unwrap(),
            Inbound::DiffPick
        ));
        assert!(matches!(handle(Inbound::DiffPick), HostAction::DiffPick));
    }

    #[test]
    fn outbound_p4_diff_shapes() {
        // diffLoaded：形状同 fileOpened（前端挂 diffTarget，不建标签）
        let v: Value = serde_json::from_str(&outbound_diff_loaded(
            "C:/b.md",
            "对比内容",
            "UTF-8",
            "Markdown",
        ))
        .unwrap();
        assert_eq!(v["t"], "diffLoaded");
        assert_eq!(v["path"], "C:/b.md");
        assert_eq!(v["text"], "对比内容");
        assert_eq!(v["encoding"], "UTF-8");
        assert_eq!(v["format"], "Markdown");
        // diffCancelled：仅 t 字段
        let v: Value = serde_json::from_str(&outbound_diff_cancelled()).unwrap();
        assert_eq!(v["t"], "diffCancelled");
        assert_eq!(v.as_object().map(|m| m.len()), Some(1));
    }

    /* ---------- P-A：插件体系（pluginList / pluginSetEnabled / pluginUninstall） ---------- */

    #[test]
    fn parses_plugin_commands() {
        // pluginList 无载荷
        assert!(matches!(
            parse_inbound(r#"{"t":"pluginList"}"#).unwrap(),
            Inbound::PluginList
        ));
        // pluginSetEnabled 完整
        match parse_inbound(r#"{"t":"pluginSetEnabled","id":"crabpad-lang-toml","enabled":false}"#)
            .unwrap()
        {
            Inbound::PluginSetEnabled { id, enabled } => {
                assert_eq!(id, "crabpad-lang-toml");
                assert!(!enabled);
            }
            _ => panic!("pluginSetEnabled 解析错误"),
        }
        // 非法 id / 缺字段 / enabled 非布尔拒绝
        assert!(
            parse_inbound(r#"{"t":"pluginSetEnabled","id":"../hack","enabled":true}"#).is_err()
        );
        assert!(parse_inbound(r#"{"t":"pluginSetEnabled","id":"p"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"pluginSetEnabled","id":"p","enabled":"yes"}"#).is_err());
        // pluginUninstall
        match parse_inbound(r#"{"t":"pluginUninstall","id":"p-x"}"#).unwrap() {
            Inbound::PluginUninstall { id } => assert_eq!(id, "p-x"),
            _ => panic!("pluginUninstall 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"pluginUninstall","id":"Bad"}"#).is_err());
        // handle 映射
        assert!(matches!(
            handle(Inbound::PluginSetEnabled { id: "p".into(), enabled: true }),
            HostAction::PluginSetEnabled { id: ref i, enabled: true } if i == "p"
        ));
        assert!(
            matches!(handle(Inbound::PluginUninstall { id: "p".into() }), HostAction::PluginUninstall(i) if i == "p")
        );
    }

    #[test]
    fn outbound_plugin_shapes() {
        let items = vec![
            serde_json::json!({ "id": "p", "name": "P", "version": "1.0.0", "description": "", "error": null, "enabled": true, "manifest": {} }),
        ];
        let v: Value =
            serde_json::from_str(&outbound_plugin_list(items, Some(r"D:\plugins"))).unwrap();
        assert_eq!(v["t"], "pluginListResult");
        assert_eq!(v["plugins"][0]["id"], "p");
        assert_eq!(v["pluginsDir"], r"D:\plugins");
        let v: Value = serde_json::from_str(&outbound_plugin_list(Vec::new(), None)).unwrap();
        assert!(v["plugins"].as_array().unwrap().is_empty());
        assert!(v["pluginsDir"].is_null());
        // setEnabled/uninstall 结果：成功无 error；失败附 error
        let v: Value = serde_json::from_str(&outbound_plugin_set_enabled(true, None)).unwrap();
        assert_eq!(v["t"], "pluginSetEnabledResult");
        assert_eq!(v["ok"], true);
        assert!(v.get("error").is_none());
        let v: Value =
            serde_json::from_str(&outbound_plugin_uninstall(false, Some("目录被占用"))).unwrap();
        assert_eq!(v["t"], "pluginUninstallResult");
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "目录被占用");
    }

    #[test]
    fn outbound_meminfo_shapes() {
        // memInfo / memRelease 无载荷；未知 t 拒绝
        assert!(matches!(
            parse_inbound(r#"{"t":"memInfo"}"#).unwrap(),
            Inbound::MemInfo
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"memRelease"}"#).unwrap(),
            Inbound::MemRelease
        ));
        assert!(parse_inbound(r#"{"t":"memInfoX"}"#).is_err());
        assert!(matches!(handle(Inbound::MemInfo), HostAction::MemInfo));
        assert!(matches!(
            handle(Inbound::MemRelease),
            HostAction::MemRelease
        ));
        // memInfoResult：数值载荷与 error 分支
        let v: Value = serde_json::from_str(&outbound_mem_info(1, 2, 3, 4, 5, None)).unwrap();
        assert_eq!(v["t"], "memInfoResult");
        assert_eq!(v["hostWS"], 1);
        assert_eq!(v["hostPriv"], 2);
        assert_eq!(v["webWS"], 3);
        assert_eq!(v["webPriv"], 4);
        assert_eq!(v["webProcCount"], 5);
        let v: Value =
            serde_json::from_str(&outbound_mem_info(0, 0, 0, 0, 0, Some("boom"))).unwrap();
        assert_eq!(v["error"], "boom");
        // memReleaseResult：计数载荷
        let v: Value = serde_json::from_str(&outbound_mem_release(3, 1, None)).unwrap();
        assert_eq!(v["t"], "memReleaseResult");
        assert_eq!(v["ok"], true);
        assert_eq!(v["releasedProc"], 3);
        assert_eq!(v["failedProc"], 1);
        let v: Value = serde_json::from_str(&outbound_mem_release(0, 2, Some("快照失败"))).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "快照失败");
    }

    /* ---------- 会议纪要（M1：9 入站 + 4 出站） ---------- */

    #[test]
    fn parses_meeting_inbound_messages() {
        // 无载荷六命令 + 录音开关两命令
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingPause"}"#).unwrap(),
            Inbound::MeetingPause
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingResume"}"#).unwrap(),
            Inbound::MeetingResume
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingStop"}"#).unwrap(),
            Inbound::MeetingStop
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingCancel"}"#).unwrap(),
            Inbound::MeetingCancel
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingStatus"}"#).unwrap(),
            Inbound::MeetingStatus
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingRecordOn"}"#).unwrap(),
            Inbound::MeetingRecordOn
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingRecordOff"}"#).unwrap(),
            Inbound::MeetingRecordOff
        ));
        // meetingNotes：缺 text 拒绝
        match parse_inbound(r##"{"t":"meetingNotes","text":"# 笔记"}"##).unwrap() {
            Inbound::MeetingNotes { text } => assert_eq!(text, "# 笔记"),
            _ => panic!("meetingNotes 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"meetingNotes"}"#).is_err());
        // M3：meetingSummarize（text 必填）/ meetingUpdateTranscript（三字段必填）
        match parse_inbound(r##"{"t":"meetingSummarize","text":"# 笔记"}"##).unwrap() {
            Inbound::MeetingSummarize { text, .. } => assert_eq!(text, "# 笔记"),
            _ => panic!("meetingSummarize 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"meetingSummarize"}"#).is_err());
        match parse_inbound(
            r##"{"t":"meetingUpdateTranscript","seq":7,"speaker":"王五","text":"修正"}"##,
        )
        .unwrap()
        {
            Inbound::MeetingUpdateTranscript { seq, speaker, text } => {
                assert_eq!((seq, speaker.as_str(), text.as_str()), (7, "王五", "修正"));
            }
            _ => panic!("meetingUpdateTranscript 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"meetingUpdateTranscript","seq":1,"speaker":"a"}"#).is_err());
        // handle 映射
        assert!(matches!(
            handle(Inbound::MeetingSummarize { text: "x".into(), title: None, participants: None }),
            HostAction::MeetingSummarize { text: ref t, .. } if t == "x"
        ));
        assert!(matches!(
            handle(Inbound::MeetingUpdateTranscript { seq: 3, speaker: "a".into(), text: "b".into() }),
            HostAction::MeetingUpdateTranscript { seq: 3, speaker: ref sp, text: ref t }
                if sp == "a" && t == "b"
        ));
        // M4+列表迭代：meetingList/ModeOn/ModeOff 无参；Open/Rename 必填
        assert!(parse_inbound(r#"{"t":"meetingList"}"#).is_ok());
        assert!(parse_inbound(r#"{"t":"meetingModeOn"}"#).is_ok());
        assert!(parse_inbound(r#"{"t":"meetingModeOff"}"#).is_ok());
        assert!(parse_inbound(r#"{"t":"meetingOpen"}"#).is_err());
        match parse_inbound(r#"{"t":"meetingOpen","id":"x"}"#).unwrap() {
            Inbound::MeetingOpen { id } => assert_eq!(id, "x"),
            _ => panic!("meetingOpen 解析错误"),
        }
        match parse_inbound(r#"{"t":"meetingRename","title":"周会"}"#).unwrap() {
            Inbound::MeetingRename { title } => assert_eq!(title, "周会"),
            _ => panic!("meetingRename 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"meetingRename"}"#).is_err());
        // M4：崩溃恢复三命令 + reveal（id/name 必填）
        assert!(
            parse_inbound(r#"{"t":"meetingRecover"}"#).is_err(),
            "recover 已退役：open 统一承载"
        );
        assert!(parse_inbound(r#"{"t":"meetingArchive"}"#).is_err());
        match parse_inbound(r#"{"t":"meetingReveal","name":"minutes.md"}"#).unwrap() {
            Inbound::MeetingReveal { name } => assert_eq!(name, "minutes.md"),
            _ => panic!("meetingReveal 解析错误"),
        }
        assert!(parse_inbound(r#"{"t":"meetingReveal"}"#).is_err());
        // 总录音回放：meetingAudioMerge 无参数；回包带 meetingId + ok/error
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingAudioMerge"}"#).unwrap(),
            Inbound::MeetingAudioMerge
        ));
        // M4 docx 导出仍留白名单外（M4 实施前前端不发送）
        assert!(parse_inbound(r#"{"t":"meetingExportDocx"}"#).is_err());
        // Task 7：meetingSearch（query 必填非空、mode 枚举、project/limit 可选）
        match parse_inbound(
            r#"{"t":"meetingSearch","query":" 数据库方案 ","mode":"lexical","project":"项目","limit":20}"#,
        )
        .unwrap()
        {
            Inbound::MeetingSearch {
                query,
                mode,
                project,
                limit,
            } => {
                assert_eq!(query, "数据库方案", "query 应 trim");
                assert_eq!(mode, MeetingSearchMode::Lexical);
                assert_eq!(project.as_deref(), Some("项目"));
                assert_eq!(limit, Some(20));
            }
            _ => panic!("meetingSearch 解析错误"),
        }
        // mode 枚举三值合法；空/非法 mode 拒绝
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingSearch","query":"x","mode":"semantic"}"#).unwrap(),
            Inbound::MeetingSearch { mode: MeetingSearchMode::Semantic, .. }
        ));
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingSearch","query":"x","mode":"hybrid"}"#).unwrap(),
            Inbound::MeetingSearch { mode: MeetingSearchMode::Hybrid, .. }
        ));
        assert!(parse_inbound(r#"{"t":"meetingSearch","query":"x","mode":"vector"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"meetingSearch","query":"  ","mode":"lexical"}"#).is_err());
        assert!(parse_inbound(r#"{"t":"meetingSearch","mode":"lexical"}"#).is_err());
        // limit=0 视为缺省（前端默认 50 由宿主流程补）；limit 上限钳到 200
        match parse_inbound(r#"{"t":"meetingSearch","query":"x","mode":"lexical","limit":99999}"#)
            .unwrap()
        {
            Inbound::MeetingSearch { limit, .. } => assert_eq!(limit, Some(200)),
            _ => panic!("limit 钳制错误"),
        }
        assert!(matches!(
            parse_inbound(r#"{"t":"meetingSearch","query":"x","mode":"lexical"}"#).unwrap(),
            Inbound::MeetingSearch { project: None, limit: None, .. }
        ));
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::MeetingSearch {
                query: "q".into(),
                mode: MeetingSearchMode::Lexical,
                project: None,
                limit: None
            }),
            HostAction::MeetingSearch { mode: MeetingSearchMode::Lexical, .. }
        ));
        // handle 映射透传
        assert!(matches!(
            handle(Inbound::MeetingStatus),
            HostAction::MeetingStatus
        ));
        assert!(matches!(
            handle(Inbound::MeetingNotes { text: "x".into() }),
            HostAction::MeetingNotes { text: ref t } if t == "x"
        ));
    }

    #[test]
    fn outbound_meeting_shapes() {
        // meetingActionResult：action/state/seconds 齐全；错误分支
        let v: Value =
            serde_json::from_str(&outbound_meeting_action_result("pause", "paused", 95, None))
                .unwrap();
        assert_eq!(v["t"], "meetingActionResult");
        assert_eq!(v["action"], "pause");
        assert_eq!(v["state"], "paused");
        assert_eq!(v["seconds"], 95);
        assert!(v.get("error").is_none(), "成功回包不应有 error 字段");
        let v: Value = serde_json::from_str(&outbound_meeting_action_result(
            "stop",
            "recording",
            10,
            Some("非法转移"),
        ))
        .unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "非法转移");

        // meetingStatusResult：完整状态、参会人和录音元数据
        let v: Value = serde_json::from_str(&outbound_meeting_status_result(
            "recording",
            120,
            3,
            4,
            None,
            &serde_json::json!([]),
            &serde_json::json!([{"name":"A","organization":"O","title":"T","contact":"C"}]),
            100,
            &serde_json::json!(["chunk-001.wav"]),
            &serde_json::json!({"bundled": true, "running": false}),
            true,
        ))
        .unwrap();
        assert_eq!(v["t"], "meetingStatusResult");
        assert_eq!(v["state"], "recording");
        assert_eq!(v["seconds"], 120);
        assert_eq!(v["chunksDone"], 3);
        assert_eq!(v["chunksTotal"], 4);
        assert!(v["lastTranscript"].is_null());
        assert_eq!(v["participants"][0]["organization"], "O");
        assert_eq!(v["createdAt"], 100);
        assert_eq!(v["recordings"][0], "chunk-001.wav");
        assert_eq!(v["localEngine"]["bundled"], true);
        assert_eq!(v["localEngine"]["running"], false);
        assert_eq!(v["llmConfigured"], true);

        // meetingEvent：seq/kind/payload 三段
        let v: Value = serde_json::from_str(&outbound_meeting_event(
            7,
            "stateChanged",
            serde_json::json!({ "state": "paused" }),
        ))
        .unwrap();
        assert_eq!(v["t"], "meetingEvent");
        assert_eq!(v["seq"], 7);
        assert_eq!(v["kind"], "stateChanged");
        assert_eq!(v["payload"]["state"], "paused");

        // meetingSummaryResult：成功 markdown/path；失败 error
        let v: Value = serde_json::from_str(&outbound_meeting_summary_result(
            "test",
            Some("# 纪要"),
            Some(r"D:\m\minutes.md"),
            None,
        ))
        .unwrap();
        assert_eq!(v["t"], "meetingSummaryResult");
        assert_eq!(v["ok"], true);
        assert_eq!(v["markdown"], "# 纪要");
        assert_eq!(v["path"], r"D:\m\minutes.md");
        let v: Value = serde_json::from_str(&outbound_meeting_summary_result(
            "test",
            None,
            None,
            Some("LLM 未配置"),
        ))
        .unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "LLM 未配置");

        // meetingListResult：sessions 数组透传
        let v: Value = serde_json::from_str(&outbound_meeting_list_result(
            &serde_json::json!([{ "id": "20260910-080000", "phase": "paused" }]),
        ))
        .unwrap();
        assert_eq!(v["t"], "meetingListResult");
        assert_eq!(v["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(v["sessions"][0]["phase"], "paused");

        // meetingSearchResult：query/mode 回显 + items + degraded；error 仅失败时出现
        let v: Value = serde_json::from_str(&outbound_meeting_search_result(
            "数据库方案",
            MeetingSearchMode::Lexical,
            &serde_json::json!([{
                "meetingId": "m1", "project": "项目", "title": "评审会", "kind": "transcript",
                "snippet": "[数据库方案] 通过", "createdAt": 100, "t0": 0, "t1": 30, "dir": "D:\\m"
            }]),
            false,
            None,
        ))
        .unwrap();
        assert_eq!(v["t"], "meetingSearchResult");
        assert_eq!(v["query"], "数据库方案");
        assert_eq!(v["mode"], "lexical");
        assert_eq!(v["degraded"], false);
        assert!(v.get("error").is_none(), "成功回包不应有 error 字段");
        assert_eq!(v["items"][0]["kind"], "transcript");
        assert_eq!(v["items"][0]["t0"], 0);
        let v: Value = serde_json::from_str(&outbound_meeting_search_result(
            "q",
            MeetingSearchMode::Semantic,
            &serde_json::json!([]),
            true,
            Some("CapabilityUnavailable: semantic index not built"),
        ))
        .unwrap();
        assert_eq!(v["mode"], "semantic");
        assert_eq!(v["degraded"], true);
        assert!(v["error"].as_str().unwrap().contains("CapabilityUnavailable"));
        // meetingAudioMergeResult：成功无 error 字段；失败带 error
        let v: Value = serde_json::from_str(&outbound_meeting_audio_merge_result("m1", None))
            .unwrap();
        assert_eq!(v["t"], "meetingAudioMergeResult");
        assert_eq!(v["meetingId"], "m1");
        assert_eq!(v["ok"], true);
        assert!(v.get("error").is_none());
        let v: Value =
            serde_json::from_str(&outbound_meeting_audio_merge_result("m1", Some("无录音切片")))
                .unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "无录音切片");
        // meetingOpenResult：成功全字段 / 失败 error
        let v: Value = serde_json::from_str(&outbound_meeting_open_result(
            "id1",
            "D:/m",
            "done",
            60,
            "# 笔记",
            Some("# 纪要"),
            &serde_json::json!([]),
            &serde_json::json!([]),
            1,
            &serde_json::json!([]),
            None,
        ))
        .unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["meetingId"], "id1");
        let v: Value = serde_json::from_str(&outbound_meeting_open_result(
            "id1",
            "D:/m",
            "done",
            60,
            "# 笔记",
            Some("# 纪要"),
            &serde_json::json!([]),
            &serde_json::json!([{ "name": "A" }]),
            123,
            &serde_json::json!(["chunk-001.wav"]),
            None,
        ))
        .unwrap();
        assert_eq!(v["participants"][0]["name"], "A");
        assert_eq!(v["createdAt"], 123);
        assert_eq!(v["recordings"][0], "chunk-001.wav");
        let v: Value = serde_json::from_str(&outbound_meeting_open_result(
            "",
            "",
            "",
            0,
            "",
            None,
            &serde_json::json!([]),
            &serde_json::json!([]),
            0,
            &serde_json::json!([]),
            Some("缺目录"),
        ))
        .unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "缺目录");
    }
}
