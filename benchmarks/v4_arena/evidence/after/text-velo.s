# Velo target x86_64-pc-windows-msvc Native [sse3, ssse3, cmpxchg16b, sse41, sse42, avx, avx2, fma, popcnt, bmi1, bmi2, lzcnt]
# Velo function main
# source benchmarks/v4_arena/text.vl:3:1
velo_fn_0d6e4079e36703ebd37c00722f5891d28b0e2811dc114b129215123adcce3605:
  pushq %rbp
  unwind PushFrameRegs { offset_upward_to_caller_sp: 16 }
  movq %rsp, %rbp
  unwind DefineNewFrame { offset_upward_to_caller_sp: 16, offset_downward_to_clobbers: 64 }
  subq $0xe0, %rsp
  movq %rbx, 0xa0(%rsp)
  unwind SaveReg { clobber_offset: 0, reg: p3i }
  movq %rsi, 0xa8(%rsp)
  unwind SaveReg { clobber_offset: 8, reg: p6i }
  movq %rdi, 0xb0(%rsp)
  unwind SaveReg { clobber_offset: 16, reg: p7i }
  movq %r12, 0xb8(%rsp)
  unwind SaveReg { clobber_offset: 24, reg: p12i }
  movq %r13, 0xc0(%rsp)
  unwind SaveReg { clobber_offset: 32, reg: p13i }
  movq %r14, 0xc8(%rsp)
  unwind SaveReg { clobber_offset: 40, reg: p14i }
  movq %r15, 0xd0(%rsp)
  unwind SaveReg { clobber_offset: 48, reg: p15i }
block0:
  load_ext_name userextname2+0, %rax
  movl (%rax), %edi
  movl 4(%rax), %eax
  load_ext_name userextname0+0, %rcx
  movl $0x4, %edx
  load_ext_name userextname1+0, %r8
  movl $0x1b, %r9d
  movl %edi, 0x20(%rsp)
  movl %eax, 0x28(%rsp)
  load_ext_name userextname3+0, %r10
  call    *%r10
  movl $0x1, %ecx
  uninit  %rsi
  xorq %rsi, %rsi
  load_ext_name userextname4+0, %r8
  movq %rsi, %rdx
  call    *%r8
  movq %rax, %rbx
  load_ext_name userextname5+0, %rcx
  call    *%rcx
  movq %rax, %rdi
  jmp     label1
block1:
  cmpq %rdi, %rsi
  jl      label18; j label2
block2:
  jmp     label3
block3:
  jmp     label4
block4:
  load_ext_name userextname18+0, %r11
  movq %rbx, %rcx
  call    *%r11
  movq %rax, %r12
  load_ext_name userextname11+0, %r11
  movq %rbx, %rcx
  call    *%r11
  load_ext_name userextname18+0, %r11
  movq %rbx, %rcx
  call    *%r11
  uninit  %rsi
  xorq %rsi, %rsi
  leaq <offset:1>+0x50(%rsp), %rdi
  movq $0x0, (%rdi)
  movq %r12, %r14
  movq %rax, %r15
  jmp     label5
block5:
  cmpq %r15, %rsi
  jl      label8; j label6
block6:
  jmp     label7
block7:
  load_ext_name userextname13+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  uninit  %rsi
  xorq %rsi, %rsi
  load_ext_name userextname12+0, %r8
  movq %r14, %rcx
  movq %rsi, %rdx
  call    *%r8
  load_ext_name userextname13+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  load_ext_name userextname14+0, %rdx
  call    *%rdx
  movq %rsi, %rax
  movq 0xa0(%rsp), %rbx
  movq 0xa8(%rsp), %rsi
  movq 0xb0(%rsp), %rdi
  movq 0xb8(%rsp), %r12
  movq 0xc0(%rsp), %r13
  movq 0xc8(%rsp), %r14
  movq 0xd0(%rsp), %r15
  addq $0xe0, %rsp
  movq %rbp, %rsp
  popq %rbp
  retq
block8:
  leaq <offset:1>+0x58(%rsp), %r13
  leaq <offset:1>+0x60(%rsp), %r12
  load_ext_name userextname19+0, %r10
  movq %rbx, %rcx
  movq %rdi, %rdx
  movq %r13, %r8
  movq %r12, %r9
  call    *%r10
  testl %eax, %eax
  jz      label10; j label9
block10:
  movq (%r13), %rcx
  movq (%r12), %rax
  movq %rax, %r12
  load_ext_name userextname13+0, %rax
  call    *%rax
  movq %r12, %rax
  imulq (%rip) ;; implicit: %rax, %rdx
  sarq $0x15, %rdx
  movq %rdx, %r11
  shrq $0x3f, %r11
  leaq (%rdx, %r11), %r11
  imulq $0x989693, %r11, %r11
  movq %r12, %rax
  subq %r11, %rax
  imulq %rax ;; implicit: %rax, %rdx
  seto %cl
  testb %cl, %cl
  jnz     label11; j label12
block12:
  movq %r14, %rcx
  addq %rax, %rcx
  seto %al
  testb %al, %al
  jnz     label13; j label14
block14:
  jmp     label15
block15:
  addq $0x1, %rsi
  seto %r9b
  testb %r9b, %r9b
  jnz     label16; j label17
block17:
  movq %rcx, %r14
  jmp     label5
block18:
  jmp     label19
block19:
  leaq <offset:1>+(%rsp), %rcx
  movq %rcx, %r12
  load_ext_name userextname6+0, %rax
  call    *%rax
  cmpq $0x8, %rax
  movq %rax, %r14
  jnb     label21; j label20
block21:
  uninit  %rdx
  xorq %rdx, %rdx
  movl $0x8, %r8d
  leaq <offset:1>+0x20(%rsp), %r9
  load_ext_name userextname7+0, %r10
  movq %r12, %rcx
  call    *%r10
  testq %rax, %rax
  movq %rax, %r15
  jnz     label23; j label22
block23:
  movq %r14, %rax
  cmpq $0x9, %rax
  jnb     label25; j label24
block25:
  movl $0x9, %edx
  leaq <offset:1>+0x40(%rsp), %r13
  load_ext_name userextname8+0, %r10
  movq %r14, %r8
  movq %r12, %rcx
  movq %r13, %r9
  call    *%r10
  testq %rax, %rax
  jnz     label27; j label26
block27:
  movq (%r13), %r11
  cmpq $0x1, %r11
  jz      label30; j label28
block28:
  movq 8(%r13), %rdi
  load_ext_name userextname10+0, %rax
  movq %r12, %rcx
  call    *%rax
  jmp     label29
block29:
  load_ext_name userextname11+0, %rdx
  movq %rdi, %rcx
  call    *%rdx
  load_ext_name userextname11+0, %rdx
  movq %rdi, %rcx
  call    *%rdx
  movl $0x5, %edx
  load_ext_name userextname12+0, %r8
  movq %rdi, %rcx
  call    *%r8
  load_ext_name userextname13+0, %rdx
  movq %rdi, %rcx
  call    *%rdx
  load_ext_name userextname13+0, %rdx
  movq %rdi, %rcx
  call    *%rdx
  load_ext_name userextname13+0, %rdx
  movq %rdi, %rcx
  call    *%rdx
  load_ext_name userextname13+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  load_ext_name userextname14+0, %rcx
  call    *%rcx
  uninit  %rax
  xorq %rax, %rax
  movq 0xa0(%rsp), %rbx
  movq 0xa8(%rsp), %rsi
  movq 0xb0(%rsp), %rdi
  movq 0xb8(%rsp), %r12
  movq 0xc0(%rsp), %r13
  movq 0xc8(%rsp), %r14
  movq 0xd0(%rsp), %r15
  addq $0xe0, %rsp
  movq %rbp, %rsp
  popq %rbp
  retq
block30:
  movq 8(%r13), %r8
  load_ext_name userextname9+0, %r9
  movq %r15, %rdx
  movq %rbx, %rcx
  call    *%r9
  jmp     label31
block31:
  load_ext_name userextname10+0, %r8
  movq %r12, %rcx
  call    *%r8
  jmp     label32
block32:
  addq $0x1, %rsi
  seto %r11b
  testb %r11b, %r11b
  jnz     label33; j label34
block34:
  jmp     label1
block9:
  load_ext_name userextname20+0, %rcx
  movl $0x26, %edx
  load_ext_name userextname16+0, %r10
  call    *%r10
  ud2
block11:
  jmp     label35
block13:
  jmp     label35
block16:
  jmp     label35
block20:
  load_ext_name userextname17+0, %rcx
  movl $0x14, %edx
  load_ext_name userextname16+0, %r8
  call    *%r8
  ud2
block22:
  load_ext_name userextname15+0, %rcx
  movl $0x1c, %edx
  load_ext_name userextname16+0, %r10
  call    *%r10
  ud2
block24:
  load_ext_name userextname17+0, %rcx
  movl $0x14, %edx
  load_ext_name userextname16+0, %rax
  call    *%rax
  ud2
block26:
  load_ext_name userextname15+0, %rcx
  movl $0x1c, %edx
  load_ext_name userextname16+0, %r9
  call    *%r9
  ud2
block33:
  jmp     label35
block35:
  load_ext_name userextname21+0, %rcx
  movl $0x10, %edx
  load_ext_name userextname16+0, %rax
  call    *%rax
  ud2

# 1152 bytes before relocation, function-relative offsets
# @0000  +007d..+0082 b9 01 00 00 00
# @0001  +0082..+0085 48 33 f6
# @0002  +0085..+0098 49 b8 00 00 00 00 00 00 00 00 48 89 f2 41 ff d0 48 89 c3
# @0005  +0098..+00a7 48 b9 00 00 00 00 00 00 00 00 ff d1 48 89 c7
# @005f  +00b0..+00c3 49 bb 00 00 00 00 00 00 00 00 48 89 d9 41 ff d3 49 89 c4
# @0061  +00c3..+00d3 49 bb 00 00 00 00 00 00 00 00 48 89 d9 41 ff d3
# @0063  +00d3..+00e3 49 bb 00 00 00 00 00 00 00 00 48 89 d9 41 ff d3
# @0064  +00e6..+00ee 48 8d bc 24 80 00 00 00
# @0066  +00ee..+00fb 48 c7 07 00 00 00 00 4d 89 e6 49 89 c7
# @007d  +0104..+0113 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @007f  +0116..+0129 49 b8 00 00 00 00 00 00 00 00 4c 89 f1 48 89 f2 41 ff d0
# @0082  +0129..+0138 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @0067  +018b..+0193 4c 8d ac 24 88 00 00 00
# @0068  +0193..+019b 4c 8d a4 24 90 00 00 00
# @006e  +019b..+01b4 49 ba 00 00 00 00 00 00 00 00 48 89 d9 48 89 fa 4d 89 e8 4d 89 e1 41 ff d2
# @0074  +01bc..+01c0 49 8b 4d 00
# @0075  +01c0..+01c7 49 8b 04 24 49 89 c4
# @0076  +01c7..+01d6 48 b8 00 00 00 00 00 00 00 00 ff d0 4c 89 e0
# @0079  +01f8..+0206 48 f7 e8 0f 90 c1 84 c9 0f 85 56 02 00 00
# @007a  +0209..+0217 48 03 c8 0f 90 c0 84 c0 0f 85 45 02 00 00
# @007c  +0217..+0228 48 83 c6 01 41 0f 90 c1 45 84 c9 0f 85 34 02 00 00
# @0084  +0230..+0238 48 8d 4c 24 30 49 89 cc
# @0089  +0238..+0244 48 b8 00 00 00 00 00 00 00 00 ff d0
# @0088  +025a..+025f 4c 8d 4c 24 50
# @001d  +025f..+026f 49 ba 00 00 00 00 00 00 00 00 4c 89 e1 41 ff d2
# @0087  +028d..+0292 4c 8d 6c 24 70
# @002b  +0292..+02a8 49 ba 00 00 00 00 00 00 00 00 4d 89 f0 4c 89 e1 4d 89 e9 41 ff d2
# @0032  +02b1..+02b5 4d 8b 5d 00
# @0035  +02bf..+02c3 49 8b 7d 08
# @0039  +02c3..+02d2 48 b8 00 00 00 00 00 00 00 00 4c 89 e1 ff d0
# @0054  +02d2..+02e1 48 ba 00 00 00 00 00 00 00 00 48 89 f9 ff d2
# @0055  +02e1..+02f0 48 ba 00 00 00 00 00 00 00 00 48 89 f9 ff d2
# @0056  +02f0..+02f5 ba 05 00 00 00
# @0057  +02f5..+0305 49 b8 00 00 00 00 00 00 00 00 48 89 f9 41 ff d0
# @0059  +0305..+0314 48 ba 00 00 00 00 00 00 00 00 48 89 f9 ff d2
# @005b  +0314..+0323 48 ba 00 00 00 00 00 00 00 00 48 89 f9 ff d2
# @005c  +0323..+0332 48 ba 00 00 00 00 00 00 00 00 48 89 f9 ff d2
# @005d  +0332..+0341 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @003a  +0394..+0398 4d 8b 45 08
# @003f  +0398..+03ab 49 b9 00 00 00 00 00 00 00 00 4c 89 fa 48 89 d9 41 ff d1
# @0051  +03ab..+03bb 49 b8 00 00 00 00 00 00 00 00 4c 89 e1 41 ff d0
# @0053  +03bb..+03cc 48 83 c6 01 41 0f 90 c3 45 84 db 0f 85 90 00 00 00
# @0071  +03d1..+03d8 48 8d 0d 00 00 00 00
# @0072  +03d8..+03dd ba 26 00 00 00
# @0073  +03dd..+03ea 49 ba 00 00 00 00 00 00 00 00 41 ff d2
# @0028  +03f1..+03f8 48 8d 0d 00 00 00 00
# @0029  +03f8..+03fd ba 14 00 00 00
# @001c  +03fd..+040a 49 b8 00 00 00 00 00 00 00 00 41 ff d0
# @002c  +040c..+0413 48 8d 0d 00 00 00 00
# @002d  +0413..+0418 ba 1c 00 00 00
# @0020  +0418..+0425 49 ba 00 00 00 00 00 00 00 00 41 ff d2
# @002a  +0433..+043f 48 b8 00 00 00 00 00 00 00 00 ff d0
# @002e  +044d..+045a 49 b9 00 00 00 00 00 00 00 00 41 ff d1
# x86-64 disassembly (Intel, before relocation)
# offset   bytes                                         SSA     instruction
+00000000  55                                              -     push rbp
+00000001  48 89 e5                                        -     mov rbp, rsp
+00000004  48 81 ec e0 00 00 00                            -     sub rsp, 0xe0
+0000000b  48 89 9c 24 a0 00 00 00                         -     mov [rsp+0xa0], rbx
+00000013  48 89 b4 24 a8 00 00 00                         -     mov [rsp+0xa8], rsi
+0000001b  48 89 bc 24 b0 00 00 00                         -     mov [rsp+0xb0], rdi
+00000023  4c 89 a4 24 b8 00 00 00                         -     mov [rsp+0xb8], r12
+0000002b  4c 89 ac 24 c0 00 00 00                         -     mov [rsp+0xc0], r13
+00000033  4c 89 b4 24 c8 00 00 00                         -     mov [rsp+0xc8], r14
+0000003b  4c 89 bc 24 d0 00 00 00                         -     mov [rsp+0xd0], r15
+00000043  48 8d 05 00 00 00 00                            -     lea rax, [rip]  # reloc X86CallPCRel4 velo_fn_0d6e4079e36703ebd37c00722f5891d28b0e2811dc114b129215123adcce3605_location -4
+0000004a  8b 38                                           -     mov edi, [rax]
+0000004c  8b 40 04                                        -     mov eax, [rax+4]
+0000004f  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata1 -4
+00000056  ba 04 00 00 00                                  -     mov edx, 4
+0000005b  4c 8d 05 00 00 00 00                            -     lea r8, [rip]  # reloc X86CallPCRel4 .Ldata2 -4
+00000062  41 b9 1b 00 00 00                               -     mov r9d, 0x1b
+00000068  89 7c 24 20                                     -     mov [rsp+0x20], edi
+0000006c  89 44 24 28                                     -     mov [rsp+0x28], eax
+00000070  49 ba 00 00 00 00 00 00 00 00                   -     mov r10, 0  # reloc Abs8 velo_frame_push +0
+0000007a  41 ff d2                                        -     call r10
+0000007d  b9 01 00 00 00                                @0000   mov ecx, 1
+00000082  48 33 f6                                      @0001   xor rsi, rsi
+00000085  49 b8 00 00 00 00 00 00 00 00                 @0002   mov r8, 0  # reloc Abs8 velo_dict_new +0
+0000008f  48 89 f2                                      @0002   mov rdx, rsi
+00000092  41 ff d0                                      @0002   call r8
+00000095  48 89 c3                                      @0002   mov rbx, rax
+00000098  48 b9 00 00 00 00 00 00 00 00                 @0005   mov rcx, 0  # reloc Abs8 velo_std_input_int +0
+000000a2  ff d1                                         @0005   call rcx
+000000a4  48 89 c7                                      @0005   mov rdi, rax
+000000a7  48 3b f7                                        -     cmp rsi, rdi
+000000aa  0f 8c 80 01 00 00                               -     jl 0x230
+000000b0  49 bb 00 00 00 00 00 00 00 00                 @005f   mov r11, 0  # reloc Abs8 velo_dict_len +0
+000000ba  48 89 d9                                      @005f   mov rcx, rbx
+000000bd  41 ff d3                                      @005f   call r11
+000000c0  49 89 c4                                      @005f   mov r12, rax
+000000c3  49 bb 00 00 00 00 00 00 00 00                 @0061   mov r11, 0  # reloc Abs8 velo_arc_retain +0
+000000cd  48 89 d9                                      @0061   mov rcx, rbx
+000000d0  41 ff d3                                      @0061   call r11
+000000d3  49 bb 00 00 00 00 00 00 00 00                 @0063   mov r11, 0  # reloc Abs8 velo_dict_len +0
+000000dd  48 89 d9                                      @0063   mov rcx, rbx
+000000e0  41 ff d3                                      @0063   call r11
+000000e3  48 33 f6                                        -     xor rsi, rsi
+000000e6  48 8d bc 24 80 00 00 00                       @0064   lea rdi, [rsp+0x80]
+000000ee  48 c7 07 00 00 00 00                          @0066   mov qword ptr [rdi], 0
+000000f5  4d 89 e6                                      @0066   mov r14, r12
+000000f8  49 89 c7                                      @0066   mov r15, rax
+000000fb  49 3b f7                                        -     cmp rsi, r15
+000000fe  0f 8c 87 00 00 00                               -     jl 0x18b
+00000104  48 ba 00 00 00 00 00 00 00 00                 @007d   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+0000010e  48 89 d9                                      @007d   mov rcx, rbx
+00000111  ff d2                                         @007d   call rdx
+00000113  48 33 f6                                        -     xor rsi, rsi
+00000116  49 b8 00 00 00 00 00 00 00 00                 @007f   mov r8, 0  # reloc Abs8 velo_print_word +0
+00000120  4c 89 f1                                      @007f   mov rcx, r14
+00000123  48 89 f2                                      @007f   mov rdx, rsi
+00000126  41 ff d0                                      @007f   call r8
+00000129  48 ba 00 00 00 00 00 00 00 00                 @0082   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+00000133  48 89 d9                                      @0082   mov rcx, rbx
+00000136  ff d2                                         @0082   call rdx
+00000138  48 ba 00 00 00 00 00 00 00 00                   -     mov rdx, 0  # reloc Abs8 velo_frame_pop +0
+00000142  ff d2                                           -     call rdx
+00000144  48 89 f0                                        -     mov rax, rsi
+00000147  48 8b 9c 24 a0 00 00 00                         -     mov rbx, [rsp+0xa0]
+0000014f  48 8b b4 24 a8 00 00 00                         -     mov rsi, [rsp+0xa8]
+00000157  48 8b bc 24 b0 00 00 00                         -     mov rdi, [rsp+0xb0]
+0000015f  4c 8b a4 24 b8 00 00 00                         -     mov r12, [rsp+0xb8]
+00000167  4c 8b ac 24 c0 00 00 00                         -     mov r13, [rsp+0xc0]
+0000016f  4c 8b b4 24 c8 00 00 00                         -     mov r14, [rsp+0xc8]
+00000177  4c 8b bc 24 d0 00 00 00                         -     mov r15, [rsp+0xd0]
+0000017f  48 81 c4 e0 00 00 00                            -     add rsp, 0xe0
+00000186  48 89 ec                                        -     mov rsp, rbp
+00000189  5d                                              -     pop rbp
+0000018a  c3                                              -     ret
+0000018b  4c 8d ac 24 88 00 00 00                       @0067   lea r13, [rsp+0x88]
+00000193  4c 8d a4 24 90 00 00 00                       @0068   lea r12, [rsp+0x90]
+0000019b  49 ba 00 00 00 00 00 00 00 00                 @006e   mov r10, 0  # reloc Abs8 velo_dict_next +0
+000001a5  48 89 d9                                      @006e   mov rcx, rbx
+000001a8  48 89 fa                                      @006e   mov rdx, rdi
+000001ab  4d 89 e8                                      @006e   mov r8, r13
+000001ae  4d 89 e1                                      @006e   mov r9, r12
+000001b1  41 ff d2                                      @006e   call r10
+000001b4  85 c0                                           -     test eax, eax
+000001b6  0f 85 15 02 00 00                               -     jne 0x3d1
+000001bc  49 8b 4d 00                                   @0074   mov rcx, [r13]
+000001c0  49 8b 04 24                                   @0075   mov rax, [r12]
+000001c4  49 89 c4                                      @0075   mov r12, rax
+000001c7  48 b8 00 00 00 00 00 00 00 00                 @0076   mov rax, 0  # reloc Abs8 velo_arc_release +0
+000001d1  ff d0                                         @0076   call rax
+000001d3  4c 89 e0                                      @0076   mov rax, r12
+000001d6  48 f7 2d 9b 02 00 00                            -     imul qword ptr [rip+0x29b]
+000001dd  48 c1 fa 15                                     -     sar rdx, 0x15
+000001e1  49 89 d3                                        -     mov r11, rdx
+000001e4  49 c1 eb 3f                                     -     shr r11, 0x3f
+000001e8  4c 03 da                                        -     add r11, rdx
+000001eb  4d 69 db 93 96 98 00                            -     imul r11, 0x989693
+000001f2  4c 89 e0                                        -     mov rax, r12
+000001f5  49 2b c3                                        -     sub rax, r11
+000001f8  48 f7 e8                                      @0079   imul rax
+000001fb  0f 90 c1                                      @0079   seto cl
+000001fe  84 c9                                         @0079   test cl, cl
+00000200  0f 85 56 02 00 00                             @0079   jne 0x45c
+00000206  4c 89 f1                                        -     mov rcx, r14
+00000209  48 03 c8                                      @007a   add rcx, rax
+0000020c  0f 90 c0                                      @007a   seto al
+0000020f  84 c0                                         @007a   test al, al
+00000211  0f 85 45 02 00 00                             @007a   jne 0x45c
+00000217  48 83 c6 01                                   @007c   add rsi, 1
+0000021b  41 0f 90 c1                                   @007c   seto r9b
+0000021f  45 84 c9                                      @007c   test r9b, r9b
+00000222  0f 85 34 02 00 00                             @007c   jne 0x45c
+00000228  49 89 ce                                        -     mov r14, rcx
+0000022b  e9 cb fe ff ff                                  -     jmp 0xfb
+00000230  48 8d 4c 24 30                                @0084   lea rcx, [rsp+0x30]
+00000235  49 89 cc                                      @0084   mov r12, rcx
+00000238  48 b8 00 00 00 00 00 00 00 00                 @0089   mov rax, 0  # reloc Abs8 velo_input_token_into +0
+00000242  ff d0                                         @0089   call rax
+00000244  48 83 f8 08                                     -     cmp rax, 8
+00000248  49 89 c6                                        -     mov r14, rax
+0000024b  0f 82 a0 01 00 00                               -     jb 0x3f1
+00000251  48 33 d2                                        -     xor rdx, rdx
+00000254  41 b8 08 00 00 00                               -     mov r8d, 8
+0000025a  4c 8d 4c 24 50                                @0088   lea r9, [rsp+0x50]
+0000025f  49 ba 00 00 00 00 00 00 00 00                 @001d   mov r10, 0  # reloc Abs8 velo_str_inline_slice +0
+00000269  4c 89 e1                                      @001d   mov rcx, r12
+0000026c  41 ff d2                                      @001d   call r10
+0000026f  48 85 c0                                        -     test rax, rax
+00000272  49 89 c7                                        -     mov r15, rax
+00000275  0f 84 91 01 00 00                               -     je 0x40c
+0000027b  4c 89 f0                                        -     mov rax, r14
+0000027e  48 83 f8 09                                     -     cmp rax, 9
+00000282  0f 82 9f 01 00 00                               -     jb 0x427
+00000288  ba 09 00 00 00                                  -     mov edx, 9
+0000028d  4c 8d 6c 24 70                                @0087   lea r13, [rsp+0x70]
+00000292  49 ba 00 00 00 00 00 00 00 00                 @002b   mov r10, 0  # reloc Abs8 velo_str_try_parse_i64 +0
+0000029c  4d 89 f0                                      @002b   mov r8, r14
+0000029f  4c 89 e1                                      @002b   mov rcx, r12
+000002a2  4d 89 e9                                      @002b   mov r9, r13
+000002a5  41 ff d2                                      @002b   call r10
+000002a8  48 85 c0                                        -     test rax, rax
+000002ab  0f 84 90 01 00 00                               -     je 0x441
+000002b1  4d 8b 5d 00                                   @0032   mov r11, [r13]
+000002b5  49 83 fb 01                                     -     cmp r11, 1
+000002b9  0f 84 d5 00 00 00                               -     je 0x394
+000002bf  49 8b 7d 08                                   @0035   mov rdi, [r13+8]
+000002c3  48 b8 00 00 00 00 00 00 00 00                 @0039   mov rax, 0  # reloc Abs8 velo_token_drop +0
+000002cd  4c 89 e1                                      @0039   mov rcx, r12
+000002d0  ff d0                                         @0039   call rax
+000002d2  48 ba 00 00 00 00 00 00 00 00                 @0054   mov rdx, 0  # reloc Abs8 velo_arc_retain +0
+000002dc  48 89 f9                                      @0054   mov rcx, rdi
+000002df  ff d2                                         @0054   call rdx
+000002e1  48 ba 00 00 00 00 00 00 00 00                 @0055   mov rdx, 0  # reloc Abs8 velo_arc_retain +0
+000002eb  48 89 f9                                      @0055   mov rcx, rdi
+000002ee  ff d2                                         @0055   call rdx
+000002f0  ba 05 00 00 00                                @0056   mov edx, 5
+000002f5  49 b8 00 00 00 00 00 00 00 00                 @0057   mov r8, 0  # reloc Abs8 velo_print_word +0
+000002ff  48 89 f9                                      @0057   mov rcx, rdi
+00000302  41 ff d0                                      @0057   call r8
+00000305  48 ba 00 00 00 00 00 00 00 00                 @0059   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+0000030f  48 89 f9                                      @0059   mov rcx, rdi
+00000312  ff d2                                         @0059   call rdx
+00000314  48 ba 00 00 00 00 00 00 00 00                 @005b   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+0000031e  48 89 f9                                      @005b   mov rcx, rdi
+00000321  ff d2                                         @005b   call rdx
+00000323  48 ba 00 00 00 00 00 00 00 00                 @005c   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+0000032d  48 89 f9                                      @005c   mov rcx, rdi
+00000330  ff d2                                         @005c   call rdx
+00000332  48 ba 00 00 00 00 00 00 00 00                 @005d   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+0000033c  48 89 d9                                      @005d   mov rcx, rbx
+0000033f  ff d2                                         @005d   call rdx
+00000341  48 b9 00 00 00 00 00 00 00 00                   -     mov rcx, 0  # reloc Abs8 velo_frame_pop +0
+0000034b  ff d1                                           -     call rcx
+0000034d  48 33 c0                                        -     xor rax, rax
+00000350  48 8b 9c 24 a0 00 00 00                         -     mov rbx, [rsp+0xa0]
+00000358  48 8b b4 24 a8 00 00 00                         -     mov rsi, [rsp+0xa8]
+00000360  48 8b bc 24 b0 00 00 00                         -     mov rdi, [rsp+0xb0]
+00000368  4c 8b a4 24 b8 00 00 00                         -     mov r12, [rsp+0xb8]
+00000370  4c 8b ac 24 c0 00 00 00                         -     mov r13, [rsp+0xc0]
+00000378  4c 8b b4 24 c8 00 00 00                         -     mov r14, [rsp+0xc8]
+00000380  4c 8b bc 24 d0 00 00 00                         -     mov r15, [rsp+0xd0]
+00000388  48 81 c4 e0 00 00 00                            -     add rsp, 0xe0
+0000038f  48 89 ec                                        -     mov rsp, rbp
+00000392  5d                                              -     pop rbp
+00000393  c3                                              -     ret
+00000394  4d 8b 45 08                                   @003a   mov r8, [r13+8]
+00000398  49 b9 00 00 00 00 00 00 00 00                 @003f   mov r9, 0  # reloc Abs8 velo_dict_add_i64 +0
+000003a2  4c 89 fa                                      @003f   mov rdx, r15
+000003a5  48 89 d9                                      @003f   mov rcx, rbx
+000003a8  41 ff d1                                      @003f   call r9
+000003ab  49 b8 00 00 00 00 00 00 00 00                 @0051   mov r8, 0  # reloc Abs8 velo_token_drop +0
+000003b5  4c 89 e1                                      @0051   mov rcx, r12
+000003b8  41 ff d0                                      @0051   call r8
+000003bb  48 83 c6 01                                   @0053   add rsi, 1
+000003bf  41 0f 90 c3                                   @0053   seto r11b
+000003c3  45 84 db                                      @0053   test r11b, r11b
+000003c6  0f 85 90 00 00 00                             @0053   jne 0x45c
+000003cc  e9 d6 fc ff ff                                  -     jmp 0xa7
+000003d1  48 8d 0d 00 00 00 00                          @0071   lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata5 -4
+000003d8  ba 26 00 00 00                                @0072   mov edx, 0x26
+000003dd  49 ba 00 00 00 00 00 00 00 00                 @0073   mov r10, 0  # reloc Abs8 velo_panic +0
+000003e7  41 ff d2                                      @0073   call r10
+000003ea  0f 0b                                           -     ud2
+000003ec  e9 6b 00 00 00                                  -     jmp 0x45c
+000003f1  48 8d 0d 00 00 00 00                          @0028   lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata4 -4
+000003f8  ba 14 00 00 00                                @0029   mov edx, 0x14
+000003fd  49 b8 00 00 00 00 00 00 00 00                 @001c   mov r8, 0  # reloc Abs8 velo_panic +0
+00000407  41 ff d0                                      @001c   call r8
+0000040a  0f 0b                                           -     ud2
+0000040c  48 8d 0d 00 00 00 00                          @002c   lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata3 -4
+00000413  ba 1c 00 00 00                                @002d   mov edx, 0x1c
+00000418  49 ba 00 00 00 00 00 00 00 00                 @0020   mov r10, 0  # reloc Abs8 velo_panic +0
+00000422  41 ff d2                                      @0020   call r10
+00000425  0f 0b                                           -     ud2
+00000427  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata4 -4
+0000042e  ba 14 00 00 00                                  -     mov edx, 0x14
+00000433  48 b8 00 00 00 00 00 00 00 00                 @002a   mov rax, 0  # reloc Abs8 velo_panic +0
+0000043d  ff d0                                         @002a   call rax
+0000043f  0f 0b                                           -     ud2
+00000441  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata3 -4
+00000448  ba 1c 00 00 00                                  -     mov edx, 0x1c
+0000044d  49 b9 00 00 00 00 00 00 00 00                 @002e   mov r9, 0  # reloc Abs8 velo_panic +0
+00000457  41 ff d1                                      @002e   call r9
+0000045a  0f 0b                                           -     ud2
+0000045c  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata6 -4
+00000463  ba 10 00 00 00                                  -     mov edx, 0x10
+00000468  48 b8 00 00 00 00 00 00 00 00                   -     mov rax, 0  # reloc Abs8 velo_panic +0
+00000472  ff d0                                           -     call rax
+00000474  0f 0b                                           -     ud2
# +00000476..+00000480  not decoded (data, padding or unreachable)

# Velo function velo_main
velo_main:
  pushq %rbp
  unwind PushFrameRegs { offset_upward_to_caller_sp: 16 }
  movq %rsp, %rbp
  unwind DefineNewFrame { offset_upward_to_caller_sp: 16, offset_downward_to_clobbers: 0 }
  subq $0x20, %rsp
block0:
  call    User(userextname0)
  addq $0x20, %rsp
  movq %rbp, %rsp
  popq %rbp
  retq

# 22 bytes before relocation, function-relative offsets
# x86-64 disassembly (Intel, before relocation)
# offset   bytes                                         SSA     instruction
+00000000  55                                              -     push rbp
+00000001  48 89 e5                                        -     mov rbp, rsp
+00000004  48 83 ec 20                                     -     sub rsp, 0x20
+00000008  e8 00 00 00 00                                  -     call velo_fn_0d6e4079e36703ebd37c00722f5891d28b0e2811dc114b129215123adcce3605  # reloc X86CallPCRel4 velo_fn_0d6e4079e36703ebd37c00722f5891d28b0e2811dc114b129215123adcce3605 -4
+0000000d  48 83 c4 20                                     -     add rsp, 0x20
+00000011  48 89 ec                                        -     mov rsp, rbp
+00000014  5d                                              -     pop rbp
+00000015  c3                                              -     ret

