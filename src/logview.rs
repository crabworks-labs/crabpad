//! 大文件只读视图：内存映射 + 粗粒度行索引 + 后台索引/搜索 + 随机行访问。
//! 内存占用：1GB 文件的行索引仅约 2MB；渲染由调用方虚拟化（只取可见行）。

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use memchr::memchr;
use memmap2::Mmap;

/// 粗索引步长：每 256 行记录一个 (偏移, 行号)
const COARSE_STEP: u64 = 256;
/// 搜索结果最多记录的行数（防内存膨胀）
const MAX_MATCHES: usize = 100_000;

type IndexResult = (usize, Vec<(u64, u64)>);

pub struct SearchState {
    pub total: usize,
    pub lines: Vec<u64>,
    pub done: bool,
    rx: Option<Receiver<SearchResult>>,
    cancel: Option<Arc<AtomicBool>>,
}

struct SearchResult {
    total: usize,
    lines: Vec<u64>,
}

/// 数据源：优先内存映射（大文件零拷贝）；mmap 不可用时回退整文件读入内存
/// （某些环境/杀软会拦截 CreateFileMappingW，回退保证功能可用）
enum MapSource {
    Mmap(Arc<Mmap>),
    Mem(Arc<Vec<u8>>),
}

impl MapSource {
    fn bytes(&self) -> &[u8] {
        match self {
            MapSource::Mmap(m) => &m[..],
            MapSource::Mem(v) => &v[..],
        }
    }
    fn len(&self) -> usize {
        self.bytes().len()
    }
}

pub struct LogView {
    map: Arc<MapSource>,
    coarse: Vec<(u64, u64)>,
    total_lines: usize,
    rx: Receiver<IndexResult>,
    indexing: bool,
    pub search_state: Option<SearchState>,
}

impl LogView {
    /// 打开文件（立即返回；行索引在后台线程构建）
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let map = match unsafe { Mmap::map(&file) } {
            Ok(m) => MapSource::Mmap(Arc::new(m)),
            Err(_) => {
                let bytes = std::fs::read(path)?;
                MapSource::Mem(Arc::new(bytes))
            }
        };
        let map = Arc::new(map);
        let (tx, rx) = channel();
        if map.len() == 0 {
            return Ok(Self {
                map,
                coarse: vec![(0, 0)],
                total_lines: 0,
                rx,
                indexing: false,
                search_state: None,
            });
        }
        spawn_index(map.clone(), tx);
        Ok(Self {
            map,
            coarse: Vec::new(),
            total_lines: 0,
            rx,
            indexing: true,
            search_state: None,
        })
    }

    pub fn total(&self) -> usize {
        self.total_lines
    }
    pub fn indexing(&self) -> bool {
        self.indexing
    }

    /// 每帧调用：收后台索引/搜索结果
    pub fn poll(&mut self) {
        if self.indexing {
            if let Ok((total, coarse)) = self.rx.try_recv() {
                self.total_lines = total;
                self.coarse = coarse;
                self.indexing = false;
            }
        }
        if let Some(s) = &mut self.search_state {
            if let Some(rx) = s.rx.take() {
                match rx.try_recv() {
                    Ok(res) => {
                        s.total = res.total;
                        s.lines = res.lines;
                        s.done = true;
                    }
                    Err(_) => s.rx = Some(rx),
                }
            }
        }
    }

    /// 取第 n 行字节（去掉行尾 \r）；越界返回空
    pub fn line_text(&self, n: u64) -> &[u8] {
        if self.coarse.is_empty() || n >= self.total_lines as u64 {
            return &[];
        }
        let data = self.map.bytes();
        let idx = self.coarse.partition_point(|&(_, l)| l <= n) - 1;
        let (mut off, lno) = self.coarse[idx];
        let mut skip = n - lno;
        while skip > 0 {
            match memchr(b'\n', &data[off as usize..]) {
                Some(i) => {
                    off += i as u64 + 1;
                    skip -= 1;
                }
                None => return &[],
            }
        }
        let end = memchr(b'\n', &data[off as usize..])
            .map(|i| off as usize + i)
            .unwrap_or(data.len());
        let mut sl = &data[off as usize..end];
        if sl.ends_with(b"\r") {
            sl = &sl[..sl.len() - 1];
        }
        sl
    }

    /// 发起搜索（后台线程；自动取消上一次）
    pub fn search(&mut self, pattern: &str) {
        self.cancel_search();
        if pattern.is_empty() {
            return;
        }
        let map = self.map.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let pat = pattern.to_string();
        let c2 = cancel.clone();
        thread::spawn(move || {
            let data = map.bytes();
            let pb = pat.as_bytes();
            let mut lines = Vec::new();
            let mut total = 0usize;
            let mut offset = 0usize;
            let mut lineno = 0u64;
            while offset < data.len() {
                if c2.load(Ordering::Relaxed) {
                    return;
                }
                let end = match memchr(b'\n', &data[offset..]) {
                    Some(i) => offset + i,
                    None => data.len(),
                };
                if memchr::memmem::find(&data[offset..end], pb).is_some() {
                    total += 1;
                    if lines.len() < MAX_MATCHES {
                        lines.push(lineno);
                    }
                }
                lineno += 1;
                offset = if end < data.len() { end + 1 } else { data.len() };
            }
            let _ = tx.send(SearchResult { total, lines });
        });
        self.search_state = Some(SearchState {
            total: 0,
            lines: Vec::new(),
            done: false,
            rx: Some(rx),
            cancel: Some(cancel),
        });
    }

    pub fn cancel_search(&mut self) {
        if let Some(s) = &mut self.search_state {
            if let Some(c) = &s.cancel {
                c.store(true, Ordering::Relaxed);
            }
            s.rx = None;
            s.cancel = None;
        }
        self.search_state = None;
    }

    /// 测试用：阻塞等待索引完成
    #[cfg(test)]
    pub fn wait_indexed(&mut self) {
        if self.indexing {
            if let Ok((total, coarse)) = self.rx.recv() {
                self.total_lines = total;
                self.coarse = coarse;
                self.indexing = false;
            }
        }
    }
}

fn spawn_index(map: Arc<MapSource>, tx: Sender<IndexResult>) {
    thread::spawn(move || {
        let data = map.bytes();
        let mut coarse = vec![(0u64, 0u64)];
        let mut total = 0u64;
        let mut offset = 0usize;
        while offset < data.len() {
            match memchr(b'\n', &data[offset..]) {
                Some(i) => {
                    total += 1;
                    offset += i + 1;
                    if total % COARSE_STEP == 0 {
                        coarse.push((offset as u64, total));
                    }
                }
                None => break,
            }
        }
        // 文件末尾无换行：补记最后一行
        if !data.is_empty() && data[data.len() - 1] != b'\n' {
            total += 1;
        }
        let _ = tx.send((total as usize, coarse));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("crabpad-log-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn open_text(name: &str, content: &[u8]) -> LogView {
        let p = temp_path(name);
        fs::write(&p, content).unwrap();
        let mut v = LogView::open(&p).unwrap();
        v.wait_indexed();
        v
    }

    #[test]
    fn lines_lf_crlf_and_no_trailing_newline() {
        let v = open_text("lf.log", b"line0\nline1\r\nline2");
        assert_eq!(v.total(), 3);
        assert_eq!(v.line_text(0), b"line0");
        assert_eq!(v.line_text(1), b"line1", "CRLF 应去掉 \\r");
        assert_eq!(v.line_text(2), b"line2", "末行无换行也应可读");
        assert!(v.line_text(3).is_empty(), "越界返回空");
    }

    #[test]
    fn empty_file() {
        let v = open_text("empty.log", b"");
        assert_eq!(v.total(), 0);
        assert!(!v.indexing());
    }

    #[test]
    fn random_access_across_coarse_boundaries() {
        // 1024 行，跨 256 步长的粗索引边界
        let mut content = Vec::new();
        for i in 0..1024u32 {
            content.extend_from_slice(format!("line-{i:04}\n").as_bytes());
        }
        let v = open_text("random.log", &content);
        assert_eq!(v.total(), 1024);
        for &n in &[0u64, 1, 255, 256, 257, 511, 512, 1023] {
            assert_eq!(v.line_text(n), format!("line-{n:04}").as_bytes());
        }
    }

    #[test]
    fn search_finds_matches_and_upper_bounds() {
        let mut content = Vec::new();
        for i in 0..1000u32 {
            content.extend_from_slice(format!("[INFO] req-{} done\n", i).as_bytes());
        }
        let mut v = open_text("search.log", &content);
        v.search("req-");
        // 轮询直到完成
        let mut tries = 0;
        while !v.search_state.as_ref().map(|s| s.done).unwrap_or(false) && tries < 1000 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            v.poll();
            tries += 1;
        }
        let s = v.search_state.as_ref().unwrap();
        assert_eq!(s.total, 1000);
        assert_eq!(s.lines.len(), 1000);
        // 大小写敏感
        v.search("REQ-");
        while !v.search_state.as_ref().map(|s| s.done).unwrap_or(false) {
            std::thread::sleep(std::time::Duration::from_millis(2));
            v.poll();
        }
        assert_eq!(v.search_state.as_ref().unwrap().total, 0);
    }

    #[test]
    fn search_cancel_does_not_hang() {
        let mut content = Vec::new();
        for i in 0..200_000u32 {
            content.extend_from_slice(format!("row {i} data\n").as_bytes());
        }
        let mut v = open_text("cancel.log", &content);
        v.search("data");
        v.cancel_search();
        assert!(v.search_state.is_none());
        // 取消后再搜索应正常完成
        v.search("row");
        let mut tries = 0;
        while !v.search_state.as_ref().map(|s| s.done).unwrap_or(false) && tries < 2000 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            v.poll();
            tries += 1;
        }
        assert!(tries < 2000, "取消后搜索应能完成");
    }
}
