//! 原生导入签名必须与 velo-rt 一致。入口仅允许显式注册的运行时符号，
//! 绝不把未解析的 Velo 名字当成宿主进程可任意调用的符号。
use super::Result;
use cranelift_codegen::ir::{
    AbiParam, Signature,
    types::{F64, I8, I32, I64},
};
use cranelift_module::Module;
use velo_ir::Ret;

pub(super) fn contract(name: &str) -> Option<(usize, Ret)> {
    use Ret::*;
    if name.starts_with("velo_std_")
        || name.starts_with("velo_game_")
        || matches!(
            name,
            "velo_gpu_grid_dim" | "velo_gpu_dispatch" | "velo_ffi_resolve"
        )
    {
        return velo_rt::standard_arity(name).map(|n| (n, I64));
    }
    Some(match name {
        "velo_debug_enter" | "velo_debug_exit" | "velo_profiler_exit" => (0, Void),
        "velo_debug_point" => (3, Void),
        "velo_profiler_enter" => (1, Void),
        "velo_error_clear" => (0, Void),
        "velo_region_enter" => (0, I64),
        "velo_region_reset" => (0, I32),
        "velo_region_exit" | "velo_unique_destroy" => (1, I32),
        "velo_unique_check" | "velo_region_words_new" => (1, I64),
        "velo_region_alloc" | "velo_region_words_with_capacity" | "velo_region_words_filled" => {
            (2, I64)
        }
        "velo_unique_words_set" | "velo_unique_dict_insert" => (3, I32),
        "velo_profile_write" => (2, I32),
        "velo_write" | "velo_panic" => (2, Void),

        "velo_error_code"
        | "velo_error_code_words_abi_v4"
        | "velo_error_print"
        | "velo_frame_pop" => (0, I32),
        "velo_generator_new" => (3, I64),
        "velo_generator_yield" => (2, I32),
        "velo_print_word" | "velo_words_push" | "velo_words_pop" | "velo_iter_next" => (2, I32),
        "velo_words_set" | "velo_dict_insert" | "velo_dict_get" | "velo_dict_add_i64" => (3, I32),
        "velo_arc_retain" | "velo_arc_release" | "velo_arena_reset" | "velo_channel_close"
        | "velo_pool_drain" | "velo_pool_shutdown" | "velo_writer_flush" => (1, I32),
        "velo_channel_recv"
        | "velo_channel_send"
        | "velo_frame_location"
        | "velo_heap_peek"
        | "velo_heap_pop"
        | "velo_heap_push"
        | "velo_mutex_load"
        | "velo_scanner_i64"
        | "velo_scanner_u64"
        | "velo_scanner_f64"
        | "velo_scanner_line"
        | "velo_scanner_token"
        | "velo_str_push_str"
        | "velo_task_join"
        | "velo_vec_pop"
        | "velo_vec_push"
        | "velo_writer_i64"
        | "velo_writer_u64"
        | "velo_writer_f64" => (2, I32),
        "velo_dealloc"
        | "velo_error_set"
        | "velo_file_write_text"
        | "velo_map_get"
        | "velo_map_insert"
        | "velo_map_remove"
        | "velo_map_str_f64_get"
        | "velo_map_str_f64_insert"
        | "velo_map_str_f64_remove"
        | "velo_mutex_with"
        | "velo_vec_get"
        | "velo_vec_set"
        | "velo_writer_bytes" => (3, I32),
        "velo_file_write" | "velo_vec_slice" | "velo_dict_next" => (4, I32),
        "velo_frame_push" => (6, I32),

        "velo_clock_unix_ns"
        | "velo_map_new"
        | "velo_map_str_f64_new"
        | "velo_scanner_stdin"
        | "velo_timer_now_ns"
        | "velo_writer_stdout" => (0, I64),
        "velo_words_new" | "velo_words_len" | "velo_words_data" | "velo_dict_len" => (1, I64),
        "velo_fma_f64" | "velo_fma_f32" | "velo_scanner_pack" => (3, I64),
        "velo_str_try_parse_i64" | "velo_str_inline_slice" => (4, I64),
        "velo_input_token_into" => (1, I64),
        "velo_token_drop" => (1, Void),
        "velo_format_word" | "velo_str_compare" | "velo_words_get" | "velo_dict_new" => (2, I64),
        "velo_words_with_capacity" | "velo_words_filled" => (2, I64),
        "velo_record_new" | "velo_dict_with_capacity" => (3, I64),
        "velo_record_new_with_drop" => (4, I64),
        "velo_record_begin_drop" => (1, I64),
        "velo_arc_strong_count"
        | "velo_arena_used"
        | "velo_bytes_data"
        | "velo_bytes_len"
        | "velo_channel_new"
        | "velo_heap_len"
        | "velo_heap_new"
        | "velo_map_len"
        | "velo_map_str_f64_len"
        | "velo_mutex_new"
        | "velo_pool_new"
        | "velo_str_data"
        | "velo_str_len"
        | "velo_timer_elapsed_ms"
        | "velo_vec_capacity"
        | "velo_vec_len"
        | "velo_vec_new" => (1, I64),
        "velo_alloc"
        | "velo_arena_new"
        | "velo_error_message"
        | "velo_error_trace"
        | "velo_file_read"
        | "velo_file_read_text"
        | "velo_scanner_file"
        | "velo_str_concat"
        | "velo_str_new"
        | "velo_str_intern"
        | "velo_writer_file" => (2, I64),
        "velo_arc_alloc" | "velo_arena_alloc" | "velo_spawn" | "velo_str_slice" => (3, I64),
        "velo_realloc" => (4, I64),
        _ => return None,
    })
}

pub(super) fn validate(name: &str, count: usize, ret: Ret) -> Result<()> {
    let (arity, result) = contract(name).ok_or_else(|| format!("unknown ABI for {name}"))?;
    if (count, ret) != (arity, result) {
        return Err(format!(
            "{name}: expected {arity} arguments -> {result:?}, got {count} -> {ret:?}"
        ));
    }
    Ok(())
}

pub(super) fn signature(module: &impl Module, name: &str, count: usize, ret: Ret) -> Signature {
    let mut sig = module.make_signature();
    for pos in 0..count {
        let ty = match (name, pos) {
            ("velo_heap_new", 0) => I8,
            ("velo_frame_push", 4 | 5) | ("velo_frame_location", _) | ("velo_error_set", 0) => I32,
            ("velo_writer_f64", 1) | ("velo_map_str_f64_insert", 2) => F64,
            _ => I64,
        };
        sig.params.push(AbiParam::new(ty));
    }
    match ret {
        Ret::Void => {}
        Ret::I32 => sig.returns.push(AbiParam::new(I32)),
        Ret::I64 => sig.returns.push(AbiParam::new(I64)),
    }
    sig
}
