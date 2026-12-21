//! CLI 与语言服务共享依赖图，AST 注入仅在前端进行。
use velo_ast::{Item, ItemKind, Name};
pub use velo_pkg::{Manifest, cached, module_name, read, resolve};

/// 清单中的依赖对应根模块的 pub mod 声明。复用已有的同名导入，
/// 不生成临时源码，也不改变真实文件的字节范围。
pub fn declare_library(module: &mut velo_ast::Module, root_end: usize, alias: String) -> Name {
    let mut name = Name {
        text: alias,
        span: 0..0,
    };

    for item in &mut module.items {
        if item.span.start >= root_end {
            break;
        }
        match &item.kind {
            ItemKind::Import { path, alias }
                if path.len() == 1
                    && path[0].text == name.text
                    && alias.as_ref().is_none_or(|a| a.text == name.text) =>
            {
                name = path[0].clone();
                item.kind = ItemKind::Module(name.clone());
                item.public = true;
                return name;
            }
            ItemKind::Import { path, .. } | ItemKind::FromImport { path, .. }
                if path.first().is_some_and(|n| n.text == name.text) =>
            {
                name = path[0].clone()
            }
            _ => {}
        }
    }
    module.items.push(Item {
        attrs: Default::default(),
        public: true,
        kind: ItemKind::Module(name.clone()),
        span: name.span.clone(),
    });
    name
}
