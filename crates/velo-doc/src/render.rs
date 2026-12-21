//! Pure static HTML with a local script version of the search data. Browsers
//! commonly restrict fetch() on file://, including requests for a sibling JSON.
use crate::{
    collect::Site,
    example::{Part, plain},
    model::{Entry, Page},
};
use serde::Serialize;
use std::{fmt::Write, fs, path::Path};

#[derive(Serialize)]
struct Hit<'a> {
    module: &'a str,
    kind: &'a str,
    name: String,
    signature: &'a str,
    docs: String,
    file: &'a str,
    line: usize,
    url: String,
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn highlight(src: &str) -> String {
    use velo_lexer::TokenKind as K;
    let mut html = String::new();
    let mut position = 0;
    let mut function = false;
    for token in velo_lexer::lex(src).tokens {
        if token.span.is_empty() || token.span.start < position {
            continue;
        }
        html.push_str(&esc(&src[position..token.span.start]));
        position = token.span.end;
        let word = &src[token.span];
        let color = match token.kind {
            K::Keyword(_) | K::At => "keyword",
            K::Ident if function => "function",
            K::Ident if velo_lexer::is_contextual_keyword(word) => "keyword",
            K::Ident if word.starts_with(char::is_uppercase) => "type",
            K::Integer | K::Float => "number",
            K::Char
            | K::String
            | K::MultilineString
            | K::RawString
            | K::FStart
            | K::FText
            | K::FEnd
            | K::IncludePath => "string",
            _ => "",
        };
        function = matches!(token.kind, K::Keyword("fn") | K::At);
        if color.is_empty() {
            html.push_str(&esc(word));
        } else {
            write!(html, r#"<span class="{color}">{}</span>"#, esc(word)).unwrap();
        }
    }
    html.push_str(&esc(&src[position..]));
    html
}

fn prose(html: &mut String, parts: &[Part]) {
    for part in parts {
        match part {
            Part::Text(text) => {
                for paragraph in text.split("\n\n") {
                    html.push_str("<p>");
                    let mut words = paragraph.split('`');
                    html.push_str(&esc(words.next().unwrap()));
                    while let Some(code) = words.next() {
                        if let Some(after) = words.next() {
                            write!(html, "<code>{}</code>{}", esc(code), esc(after)).unwrap();
                        } else {
                            html.push('`');
                            html.push_str(&esc(code));
                        }
                    }
                    html.push_str("</p>");
                }
            }
            Part::Code { body, checked } => {
                let label = if *checked {
                    "<b>@test</b> 文档测试"
                } else {
                    "示例"
                };
                write!(html,r#"<figure><figcaption>{label}<button class="copy" type="button">复制代码</button></figcaption><pre><code>{}</code></pre></figure>"#,highlight(body)).unwrap();
            }
        }
    }
}

fn group(stdlib: bool) -> &'static str {
    if stdlib { "标准库" } else { "项目模块" }
}
fn count(page: &Page) -> usize {
    page.items.len()
}

/// Short Chinese descriptions are used as a directory guide. The reference
/// itself, including signatures and comments, comes exclusively from VeloDb.
fn subtitle(page: &Page) -> String {
    if page.stdlib {
        let s = match page.name.as_str() {
            "std.algo" => "区间查询、图算法、查找与排序",
            "std.async" => "并发任务与异步调度",
            "std.cli" => "命令行选项与位置参数",
            "std.collections" => "向量、映射、集合与优先队列",
            "std.crypto" => "SHA-256 散列与 Base64 编解码",
            "std.env" => "区分缺失、空值和编码错误的环境变量读取",
            "std.csv" => "CSV 表格、按列名读取与结构体映射",
            "std.excel" => "Excel 工作表读写与结构体映射",
            "std.img" => "图像变换、文字绘制与精灵图集打包",
            "std.http" => "HTTP 客户端、路由、下载与 WebSocket",
            "std.db" => "本地键值表、事务与 JSON 条件查询",
            "std.save" => "游戏存档、完整性校验与备份恢复",
            "std.num" => "多维数组、广播运算与矩阵乘法",
            "std.ai" => "有限状态机、行为树、Q 学习与程序化生成",
            "std.pdf" => "PDF 文本提取、页数查询与文档生成",
            "std.zip" => "ZIP 目录压缩、解压与条目读取",
            "std.error" => "错误类别与消息",
            "std.ffi" => "动态库、C 字符串与指针",
            "std.fmt" => "文本格式化与字符串插值",
            "std.fs" => "文件、目录与路径操作",
            "std.gpu" => "计算设备、缓冲区与并行内核",
            "std.io" => "标准输入输出与缓冲读写",
            "std.iter" => "迭代器与剩余项数",
            "std.json" => "JSON 解析与序列化",
            "std.math" => "数学常量、数值运算与随机数",
            "std.mem" => "内存区域与批量分配",
            "std.net" => "TCP、UDP 与 HTTP 网络通信",
            "std.os" => "进程环境与系统信息",
            "std.path" => "路径构造与拼接",
            "std.prelude" => "默认可用的输入、数值和集合操作",
            "std.process" => "进程参数读取",
            "std.regex" => "正则表达式匹配",
            "std.simd" => "定宽向量与并行数值运算",
            "std.str" => "字符串查找、拆分与转换",
            "std.sync" => "线程间通信与同步",
            "std.task" => "异步等待与计时",
            "std.test" => "测试断言与浮点误差比较",
            "std.text" => "Unicode 标量迭代",
            "std.time" => "时间戳和高精度计时",
            "std.wasm" => "WebAssembly 运行环境",
            _ => "",
        };
        if !s.is_empty() {
            return s.to_string();
        }
    }
    match page.description.first() {
        Some(Part::Text(text)) => text.lines().next().unwrap_or("").to_string(),
        _ => page.file.clone(),
    }
}

fn shell(site: &Site, current: Option<&Page>) -> String {
    let title = current.map_or_else(|| "模块总览".to_string(), |page| esc(&page.name));
    let mut html = format!(
        r#"<!doctype html><html lang="zh-CN"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · Velo API</title>
<link rel="icon" href="velo.svg"><link rel="stylesheet" href="style.css">
<script src="theme.js"></script><script defer src="search_index.js"></script><script defer src="site.js"></script>
</head><body>"#
    );
    html.push_str(include_str!("header.html"));
    write!(html,r#"<a class="overview" href="index.html" {}><svg viewBox="0 0 24 24"><path d="M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z"/></svg>模块总览</a>"#,if current.is_none(){r#"aria-current="page""#}else{""}).unwrap();
    for standard in [false, true] {
        let mut pages = site
            .pages
            .iter()
            .filter(|p| p.stdlib == standard)
            .peekable();
        if pages.peek().is_none() {
            continue;
        }
        write!(
            html,
            r#"<details open><summary>{}</summary><ul>"#,
            group(standard)
        )
        .unwrap();
        for page in pages {
            let here = if current.is_some_and(|p| p.url == page.url) {
                r#"aria-current="page""#
            } else {
                ""
            };
            let name = esc(page
                .name
                .strip_prefix("std.")
                .filter(|_| standard)
                .unwrap_or(&page.name));
            let tag = if page.header { "<small>H</small>" } else { "" };
            let prefix = if standard { "<span>std.</span>" } else { "" };
            write!(
                html,
                r#"<li><a href="{}" {here}>{prefix}{name}{tag}</a></li>"#,
                page.url
            )
            .unwrap();
        }
        html.push_str("</ul></details>");
    }
    html.push_str("</nav><main>");
    html
}

fn finish(mut html: String) -> String {
    html.push_str(r##"<footer><span>Velo API · 离线参考手册</span><a href="#top">回到顶部 ↑</a></footer></main></div></body></html>"##);
    html
}

fn overview(site: &Site) -> String {
    let mut html = shell(site, None);
    write!(
        html,
        r#"<section class="hero"><div class="eyebrow">VELO &nbsp; / &nbsp; API REFERENCE</div>
<h1>Velo <span>API</span></h1><div class="stats">
<span><b>{}</b> 模块</span><span><b>{}</b> 接口条目</span><span><b>{}</b> 文档测试</span>
</div></section>"#,
        site.pages.len(),
        site.pages.iter().map(count).sum::<usize>(),
        site.tests.len()
    )
    .unwrap();
    for standard in [false, true] {
        let pages = site
            .pages
            .iter()
            .filter(|page| page.stdlib == standard)
            .collect::<Vec<_>>();
        if pages.is_empty() {
            continue;
        }
        write!(
            html,
            r#"<h2>{} <small>{}</small></h2><div class="catalog">"#,
            group(standard),
            pages.len()
        )
        .unwrap();
        for page in pages {
            let label = if page.header { " · VLH" } else { "" };
            write!(
                html,
                r#"<a href="{}"><strong>{}</strong><small>{}{label}</small><span>{}</span></a>"#,
                page.url,
                esc(&page.name),
                count(page),
                esc(&subtitle(page))
            )
            .unwrap();
        }
        html.push_str("</div>");
    }
    finish(html)
}

fn relationships(html: &mut String, site: &Site, page: &Page, item: &Entry) {
    if item.owner.is_some() {
        return;
    }
    for peer in &site.pages {
        if peer.stdlib != page.stdlib {
            continue;
        }
        let same = peer.url == page.url;
        for other in &peer.items {
            let label = if item.kind == "trait" && other.trait_name.as_deref() == Some(&item.name) {
                "实现"
            } else if item.is_type() && other.target.as_deref() == Some(&item.name) {
                "实现"
            } else if other.kind == "trait" && item.trait_name.as_deref() == Some(&other.name) {
                "Trait"
            } else if other.is_type() && item.target.as_deref() == Some(&other.name) {
                "类型"
            } else if page.header != peer.header
                && item.name == other.name
                && item.kind == other.kind
                && peer
                    .file
                    .rsplit('/')
                    .next()
                    .and_then(|n| n.rsplit_once('.'))
                    .map(|p| p.0)
                    == page
                        .file
                        .rsplit('/')
                        .next()
                        .and_then(|n| n.rsplit_once('.'))
                        .map(|p| p.0)
            {
                if page.header { "定义" } else { "声明" }
            } else {
                continue;
            };
            let prefix = if same {
                String::new()
            } else {
                format!("{}.", esc(&peer.name))
            };
            write!(
                html,
                r#"<a class="relation" href="{}#{}">{label} · {prefix}{}</a>"#,
                peer.url,
                other.id,
                esc(&other.name)
            )
            .unwrap();
        }
    }
}

fn module(site: &Site, page: &Page) -> String {
    let mut html = shell(site, Some(page));
    let label = if page.header {
        "头文件"
    } else {
        group(page.stdlib)
    };
    write!(html,r#"<div class="crumb"><a href="index.html">模块总览</a> &nbsp; / &nbsp; {label}</div>
    <div class="module"><div class="content"><h1>{}</h1><div class="meta">{} &nbsp; · &nbsp; {} 个接口条目</div>"#,esc(&page.name),esc(&page.file), count(page)).unwrap();
    prose(&mut html, &page.description);
    let mut toc = String::from(r#"<aside><b>本页目录</b>"#);
    let mut in_section = false;
    for item in &page.items {
        let name = esc(&item.name);
        if item.owner.is_none() {
            if in_section {
                html.push_str("</section>");
            }
            in_section = true;
            html.push_str("<section>");
        }
        let member = if item.owner.is_some() { "member" } else { "" };
        let kind = item.kind;
        let id = &item.id;
        write!(toc, r##"<a class="{member}" href="#{id}">{name}</a>"##).unwrap();
        write!(html,r##"<article id="{id}" class="{member}"><h3><span class="tag {kind}">{kind}</span><a href="#{id}">{name}</a><small>L{}</small></h3><pre><code>{}</code></pre>"##,item.line,highlight(&item.signature)).unwrap();
        prose(&mut html, &item.docs);
        relationships(&mut html, site, page, item);
        html.push_str("</article>");
    }
    if in_section {
        html.push_str("</section></div>");
        html.push_str(&toc);
        html.push_str("</aside></div>");
    } else {
        html.push_str("<p>此模块没有公开声明。</p></div></div>");
    }
    finish(html)
}

fn records(site: &Site) -> Vec<Hit<'_>> {
    let mut hits = Vec::new();
    for page in &site.pages {
        hits.push(Hit {
            module: &page.name,
            name: page.name.clone(),
            kind: "module",
            signature: "",
            docs: format!("{}\n{}", subtitle(page), plain(&page.description)),
            file: &page.file,
            line: 1,
            url: page.url.clone(),
        });
        for item in &page.items {
            hits.push(Hit {
                module: &page.name,
                name: item.qualified(),
                kind: item.kind,
                signature: &item.signature,
                docs: plain(&item.docs),
                file: &page.file,
                line: item.line,
                url: format!("{}#{}", page.url, item.id),
            });
        }
    }
    hits
}

pub(crate) fn write(site: &Site, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let save = |name: &str, text: &str| {
        let path = dir.join(name);
        if path.is_symlink() {
            return Err(format!(
                "拒绝覆盖符号链接 / Refusing symlink: {}",
                path.display()
            ));
        }
        fs::write(&path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
    };
    let json = serde_json::to_string(&records(site)).map_err(|e| e.to_string())?;
    save("search_index.json", &json)?;
    let script = json
        .replace('<', r"\u003c")
        .replace('>', r"\u003e")
        .replace('\u{2028}', r"\u2028")
        .replace('\u{2029}', r"\u2029");
    save("search_index.js", &format!("window.VELO_DOCS = {script};"))?;
    save(
        "velo.svg",
        include_str!("../../../assets/icons/velo-icon.svg"),
    )?;
    save("wave.svg", include_str!("wave.svg"))?;
    save("style.css", include_str!("style.css"))?;
    save("theme.js", include_str!("theme.js"))?;
    save("site.js", include_str!("site.js"))?;
    for page in &site.pages {
        save(&page.url, &module(site, page))?;
    }
    save("index.html", &overview(site))
}
