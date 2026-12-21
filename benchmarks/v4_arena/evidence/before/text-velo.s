# Velo target x86_64-pc-windows-msvc Native [sse3, ssse3, cmpxchg16b, sse41, sse42, avx, avx2, fma, popcnt, bmi1, bmi2, lzcnt]
# Velo function main
# source benchmarks/v4_arena/text.vl:3:1
velo_fn_0d6e4079e36703ebd37c00722f5891d28b0e2811dc114b129215123adcce3605:
  pushq %rbp
  unwind PushFrameRegs { offset_upward_to_caller_sp: 16 }
  movq %rsp, %rbp
  unwind DefineNewFrame { offset_upward_to_caller_sp: 16, offset_downward_to_clobbers: 64 }
  subq $0x90, %rsp
  movq %rbx, 0x50(%rsp)
  unwind SaveReg { clobber_offset: 0, reg: p3i }
  movq %rsi, 0x58(%rsp)
  unwind SaveReg { clobber_offset: 8, reg: p6i }
  movq %rdi, 0x60(%rsp)
  unwind SaveReg { clobber_offset: 16, reg: p7i }
  movq %r12, 0x68(%rsp)
  unwind SaveReg { clobber_offset: 24, reg: p12i }
  movq %r13, 0x70(%rsp)
  unwind SaveReg { clobber_offset: 32, reg: p13i }
  movq %r14, 0x78(%rsp)
  unwind SaveReg { clobber_offset: 40, reg: p14i }
  movq %r15, 0x80(%rsp)
  unwind SaveReg { clobber_offset: 48, reg: p15i }
block0:
  load_ext_name userextname2+0, %r9
  movl (%r9), %r11d
  movl 4(%r9), %r10d
  load_ext_name userextname0+0, %rcx
  movl $0x4, %edx
  load_ext_name userextname1+0, %r8
  movl $0x1b, %r9d
  movl %r11d, 0x20(%rsp)
  movl %r10d, 0x28(%rsp)
  load_ext_name userextname3+0, %r11
  call    *%r11
  movl $0x1, %ecx
  uninit  %rsi
  xorq %rsi, %rsi
  load_ext_name userextname4+0, %r11
  movq %rsi, %rdx
  call    *%r11
  movq %rax, %r12
  load_ext_name userextname5+0, %r11
  call    *%r11
  movq %rax, %rdi
  jmp     label1
block1:
  cmpq %rdi, %rsi
  jl      label22; j label2
block2:
  jmp     label3
block3:
  jmp     label4
block4:
  load_ext_name userextname19+0, %rdx
  movq %r12, %rcx
  call    *%rdx
  movq %rax, %r13
  load_ext_name userextname7+0, %rdx
  movq %r12, %rcx
  call    *%rdx
  load_ext_name userextname19+0, %rdx
  movq %r12, %rcx
  call    *%rdx
  uninit  %rsi
  xorq %rsi, %rsi
  leaq <offset:1>+8(%rsp), %rdi
  movq $0x0, (%rdi)
  movq %r13, %rbx
  movq %rax, %r13
  jmp     label5
block5:
  cmpq %r13, %rsi
  jl      label8; j label6
block6:
  jmp     label7
block7:
  load_ext_name userextname10+0, %rsi
  movq %r12, %rcx
  call    *%rsi
  uninit  %rdi
  xorq %rdi, %rdi
  load_ext_name userextname14+0, %rsi
  movq %rbx, %rcx
  movq %rdi, %rdx
  call    *%rsi
  load_ext_name userextname10+0, %rsi
  movq %r12, %rcx
  call    *%rsi
  load_ext_name userextname15+0, %rsi
  call    *%rsi
  movq %rdi, %rax
  movq 0x50(%rsp), %rbx
  movq 0x58(%rsp), %rsi
  movq 0x60(%rsp), %rdi
  movq 0x68(%rsp), %r12
  movq 0x70(%rsp), %r13
  movq 0x78(%rsp), %r14
  movq 0x80(%rsp), %r15
  addq $0x90, %rsp
  movq %rbp, %rsp
  popq %rbp
  retq
block8:
  leaq <offset:1>+0x10(%rsp), %r15
  leaq <offset:1>+0x18(%rsp), %r14
  load_ext_name userextname20+0, %r10
  movq %r12, %rcx
  movq %rdi, %rdx
  movq %r15, %r8
  movq %r14, %r9
  call    *%r10
  testl %eax, %eax
  jz      label10; j label9
block10:
  movq (%r15), %rcx
  movq (%r14), %rax
  movq %rax, %r15
  load_ext_name userextname10+0, %r8
  call    *%r8
  uninit  %r8
  xorl %r8d, %r8d
  testb %r8b, %r8b
  jnz     label21; j label11
block11:
  uninit  %r10
  xorl %r10d, %r10d
  testb %r10b, %r10b
  jnz     label12; j label13
block13:
  movq %r15, %rax
  imulq (%rip) ;; implicit: %rax, %rdx
  sarq $0x15, %rdx
  movq %rdx, %rax
  shrq $0x3f, %rax
  leaq (%rdx, %rax), %rax
  imulq $0x989693, %rax, %rcx
  movq %r15, %rax
  subq %rcx, %rax
  imulq %rax ;; implicit: %rax, %rdx
  seto %cl
  testb %cl, %cl
  jnz     label14; j label15
block15:
  movq %rbx, %rcx
  addq %rax, %rcx
  seto %dl
  testb %dl, %dl
  jnz     label16; j label17
block17:
  jmp     label18
block18:
  addq $0x1, %rsi
  seto %r10b
  testb %r10b, %r10b
  jnz     label19; j label20
block20:
  movq %rcx, %rbx
  jmp     label5
block22:
  jmp     label23
block23:
  load_ext_name userextname6+0, %rdx
  call    *%rdx
  movq %rax, %rbx
  load_ext_name userextname7+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  load_ext_name userextname8+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  cmpq $0x8, %rax
  jnb     label25; j label24
block25:
  uninit  %rdx
  xorq %rdx, %rdx
  movl $0x8, %r8d
  load_ext_name userextname9+0, %r11
  movq %rbx, %rcx
  call    *%r11
  testq %rax, %rax
  movq %rax, %r13
  jnz     label27; j label26
block27:
  load_ext_name userextname10+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  load_ext_name userextname7+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  load_ext_name userextname8+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  cmpq $0x9, %rax
  movq %rax, %r8
  jnb     label29; j label28
block29:
  movl $0x9, %edx
  load_ext_name userextname9+0, %r10
  movq %rbx, %rcx
  call    *%r10
  testq %rax, %rax
  movq %rax, %r15
  jnz     label31; j label30
block31:
  load_ext_name userextname10+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  load_ext_name userextname11+0, %rax
  movq %r15, %rcx
  call    *%rax
  movq %rax, %r14
  load_ext_name userextname10+0, %rax
  movq %r15, %rcx
  call    *%rax
  movq %r14, %rax
  movq 0x10(%rax), %rcx
  cmpq $0x1, %rcx
  jz      label34; j label32
block32:
  movq 0x18(%rax), %rsi
  movq %rax, %r14
  load_ext_name userextname7+0, %rdx
  movq %rsi, %rcx
  call    *%rdx
  load_ext_name userextname10+0, %rdx
  movq %r14, %rcx
  call    *%rdx
  load_ext_name userextname10+0, %rdx
  movq %r13, %rcx
  call    *%rdx
  load_ext_name userextname10+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  jmp     label33
block33:
  load_ext_name userextname7+0, %r8
  movq %rsi, %rcx
  call    *%r8
  load_ext_name userextname7+0, %r8
  movq %rsi, %rcx
  call    *%r8
  movl $0x5, %edx
  load_ext_name userextname14+0, %r8
  movq %rsi, %rcx
  call    *%r8
  load_ext_name userextname10+0, %r8
  movq %rsi, %rcx
  call    *%r8
  load_ext_name userextname10+0, %r8
  movq %rsi, %rcx
  call    *%r8
  load_ext_name userextname10+0, %r8
  movq %rsi, %rcx
  call    *%r8
  load_ext_name userextname10+0, %r8
  movq %r12, %rcx
  call    *%r8
  load_ext_name userextname15+0, %r8
  call    *%r8
  uninit  %rax
  xorq %rax, %rax
  movq 0x50(%rsp), %rbx
  movq 0x58(%rsp), %rsi
  movq 0x60(%rsp), %rdi
  movq 0x68(%rsp), %r12
  movq 0x70(%rsp), %r13
  movq 0x78(%rsp), %r14
  movq 0x80(%rsp), %r15
  addq $0x90, %rsp
  movq %rbp, %rsp
  popq %rbp
  retq
block34:
  movq %rax, %rcx
  movq 0x18(%rcx), %r8
  movq %r8, %r15
  load_ext_name userextname10+0, %r9
  call    *%r9
  leaq <offset:1>+(%rsp), %r14
  load_ext_name userextname12+0, %r9
  movq %r12, %rcx
  movq %r13, %rdx
  movq %r14, %r8
  call    *%r9
  movslq %eax, %r9
  testq %r9, %r9
  jnz     label38; j label35
block35:
  movq (%r14), %r8
  movq %r8, %r9
  movq %r15, %r8
  addq %r8, %r9
  movq %r9, %r8
  seto %al
  testb %al, %al
  jnz     label36; j label37
block37:
  load_ext_name userextname13+0, %rax
  movq %r12, %rcx
  movq %r13, %rdx
  call    *%rax
  jmp     label39
block38:
  movq %r15, %r8
  load_ext_name userextname13+0, %r9
  movq %r12, %rcx
  movq %r13, %rdx
  call    *%r9
  jmp     label39
block39:
  load_ext_name userextname10+0, %rdx
  movq %r13, %rcx
  call    *%rdx
  load_ext_name userextname10+0, %rdx
  movq %rbx, %rcx
  call    *%rdx
  jmp     label40
block40:
  addq $0x1, %rsi
  seto %r9b
  testb %r9b, %r9b
  jnz     label41; j label42
block42:
  jmp     label1
block9:
  load_ext_name userextname21+0, %rcx
  movl $0x26, %edx
  load_ext_name userextname17+0, %r8
  call    *%r8
  ud2
block12:
  jmp     label43
block14:
  jmp     label43
block16:
  jmp     label43
block19:
  jmp     label43
block21:
  load_ext_name userextname22+0, %rcx
  movl $0x18, %edx
  load_ext_name userextname17+0, %rdi
  call    *%rdi
  ud2
block24:
  load_ext_name userextname18+0, %rcx
  movl $0x14, %edx
  load_ext_name userextname17+0, %r9
  call    *%r9
  ud2
block26:
  load_ext_name userextname16+0, %rcx
  movl $0x1c, %edx
  load_ext_name userextname17+0, %rdi
  call    *%rdi
  ud2
block28:
  load_ext_name userextname18+0, %rcx
  movl $0x14, %edx
  load_ext_name userextname17+0, %r8
  call    *%r8
  ud2
block30:
  load_ext_name userextname16+0, %rcx
  movl $0x1c, %edx
  load_ext_name userextname17+0, %rsi
  call    *%rsi
  ud2
block36:
  jmp     label43
block41:
  jmp     label43
block43:
  load_ext_name userextname23+0, %rcx
  movl $0x10, %edx
  load_ext_name userextname17+0, %rsi
  call    *%rsi
  ud2

# 1424 bytes before relocation, function-relative offsets
# @0000  +006f..+0074 b9 01 00 00 00
# @0001  +0074..+0077 48 33 f6
# @0002  +0077..+008a 49 bb 00 00 00 00 00 00 00 00 48 89 f2 41 ff d3 49 89 c4
# @0005  +008a..+009a 49 bb 00 00 00 00 00 00 00 00 41 ff d3 48 89 c7
# @005f  +00a3..+00b5 48 ba 00 00 00 00 00 00 00 00 4c 89 e1 ff d2 49 89 c5
# @0061  +00b5..+00c4 48 ba 00 00 00 00 00 00 00 00 4c 89 e1 ff d2
# @0063  +00c4..+00d3 48 ba 00 00 00 00 00 00 00 00 4c 89 e1 ff d2
# @0064  +00d6..+00db 48 8d 7c 24 38
# @0066  +00db..+00e8 48 c7 07 00 00 00 00 4c 89 eb 49 89 c5
# @007d  +00f1..+0100 48 be 00 00 00 00 00 00 00 00 4c 89 e1 ff d6
# @007f  +0103..+0115 48 be 00 00 00 00 00 00 00 00 48 89 d9 48 89 fa ff d6
# @0082  +0115..+0124 48 be 00 00 00 00 00 00 00 00 4c 89 e1 ff d6
# @0067  +0165..+016a 4c 8d 7c 24 40
# @0068  +016a..+016f 4c 8d 74 24 48
# @006e  +016f..+0188 49 ba 00 00 00 00 00 00 00 00 4c 89 e1 48 89 fa 4d 89 f8 4d 89 f1 41 ff d2
# @0074  +0190..+0193 49 8b 0f
# @0075  +0193..+0199 49 8b 06 49 89 c7
# @0076  +0199..+01a6 49 b8 00 00 00 00 00 00 00 00 41 ff d0
# @0078  +01a9..+01b2 45 84 c0 0f 85 34 03 00 00
# @0078  +01b5..+01be 45 84 d2 0f 85 ac 03 00 00
# @0079  +01e3..+01f1 48 f7 e8 0f 90 c1 84 c9 0f 85 79 03 00 00
# @007a  +01f4..+0202 48 03 c8 0f 90 c2 84 d2 0f 85 68 03 00 00
# @007c  +0202..+0213 48 83 c6 01 41 0f 90 c2 45 84 d2 0f 85 57 03 00 00
# @0084  +021b..+022a 48 ba 00 00 00 00 00 00 00 00 ff d2 48 89 c3
# @0013  +022a..+0239 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @0015  +0239..+0248 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @001d  +025b..+026b 49 bb 00 00 00 00 00 00 00 00 48 89 d9 41 ff d3
# @0021  +0277..+0286 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @0022  +0286..+0295 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @0024  +0295..+02a4 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @002b  +02b6..+02c6 49 ba 00 00 00 00 00 00 00 00 48 89 d9 41 ff d2
# @002f  +02d2..+02e1 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @0085  +02e1..+02f3 48 b8 00 00 00 00 00 00 00 00 4c 89 f9 ff d0 49 89 c6
# @0031  +02f3..+0305 48 b8 00 00 00 00 00 00 00 00 4c 89 f9 ff d0 4c 89 f0
# @0032  +0305..+0309 48 8b 48 10
# @0035  +0313..+031a 48 8b 70 18 49 89 c6
# @0036  +031a..+0329 48 ba 00 00 00 00 00 00 00 00 48 89 f1 ff d2
# @0037  +0329..+0338 48 ba 00 00 00 00 00 00 00 00 4c 89 f1 ff d2
# @0038  +0338..+0347 48 ba 00 00 00 00 00 00 00 00 4c 89 e9 ff d2
# @0039  +0347..+0356 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @0054  +0356..+0366 49 b8 00 00 00 00 00 00 00 00 48 89 f1 41 ff d0
# @0055  +0366..+0376 49 b8 00 00 00 00 00 00 00 00 48 89 f1 41 ff d0
# @0056  +0376..+037b ba 05 00 00 00
# @0057  +037b..+038b 49 b8 00 00 00 00 00 00 00 00 48 89 f1 41 ff d0
# @0059  +038b..+039b 49 b8 00 00 00 00 00 00 00 00 48 89 f1 41 ff d0
# @005b  +039b..+03ab 49 b8 00 00 00 00 00 00 00 00 48 89 f1 41 ff d0
# @005c  +03ab..+03bb 49 b8 00 00 00 00 00 00 00 00 48 89 f1 41 ff d0
# @005d  +03bb..+03cb 49 b8 00 00 00 00 00 00 00 00 4c 89 e1 41 ff d0
# @003a  +0410..+0417 4c 8b 41 18 4d 89 c7
# @003b  +0417..+0424 49 b9 00 00 00 00 00 00 00 00 41 ff d1
# @003e  +0424..+0429 4c 8d 74 24 30
# @003f  +0429..+0442 49 b9 00 00 00 00 00 00 00 00 4c 89 e1 4c 89 ea 4d 89 f0 41 ff d1 4c 63 c8
# @0042  +044b..+0454 4d 8b 06 4d 89 c1 4d 89 f8
# @0045  +0454..+0465 4d 03 c8 4d 89 c8 0f 90 c0 84 c0 0f 85 05 01 00 00
# @0046  +0465..+0477 48 b8 00 00 00 00 00 00 00 00 4c 89 e1 4c 89 ea ff d0
# @004c  +047f..+0492 49 b9 00 00 00 00 00 00 00 00 4c 89 e1 4c 89 ea 41 ff d1
# @0050  +0492..+04a1 48 ba 00 00 00 00 00 00 00 00 4c 89 e9 ff d2
# @0051  +04a1..+04b0 48 ba 00 00 00 00 00 00 00 00 48 89 d9 ff d2
# @0053  +04b0..+04c1 48 83 c6 01 41 0f 90 c1 45 84 c9 0f 85 a9 00 00 00
# @0071  +04c6..+04cd 48 8d 0d 00 00 00 00
# @0072  +04cd..+04d2 ba 26 00 00 00
# @0073  +04d2..+04df 49 b8 00 00 00 00 00 00 00 00 41 ff d0
# @0028  +0500..+0507 48 8d 0d 00 00 00 00
# @0029  +0507..+050c ba 14 00 00 00
# @001c  +050c..+0519 49 b9 00 00 00 00 00 00 00 00 41 ff d1
# @002c  +051b..+0522 48 8d 0d 00 00 00 00
# @002d  +0522..+0527 ba 1c 00 00 00
# @0020  +0527..+0533 48 bf 00 00 00 00 00 00 00 00 ff d7
# @002a  +0541..+054e 49 b8 00 00 00 00 00 00 00 00 41 ff d0
# @002e  +055c..+0568 48 be 00 00 00 00 00 00 00 00 ff d6
# x86-64 disassembly (Intel, before relocation)
# offset   bytes                                         SSA     instruction
+00000000  55                                              -     push rbp
+00000001  48 89 e5                                        -     mov rbp, rsp
+00000004  48 81 ec 90 00 00 00                            -     sub rsp, 0x90
+0000000b  48 89 5c 24 50                                  -     mov [rsp+0x50], rbx
+00000010  48 89 74 24 58                                  -     mov [rsp+0x58], rsi
+00000015  48 89 7c 24 60                                  -     mov [rsp+0x60], rdi
+0000001a  4c 89 64 24 68                                  -     mov [rsp+0x68], r12
+0000001f  4c 89 6c 24 70                                  -     mov [rsp+0x70], r13
+00000024  4c 89 74 24 78                                  -     mov [rsp+0x78], r14
+00000029  4c 89 bc 24 80 00 00 00                         -     mov [rsp+0x80], r15
+00000031  4c 8d 0d 00 00 00 00                            -     lea r9, [rip]  # reloc X86CallPCRel4 velo_fn_0d6e4079e36703ebd37c00722f5891d28b0e2811dc114b129215123adcce3605_location -4
+00000038  45 8b 19                                        -     mov r11d, [r9]
+0000003b  45 8b 51 04                                     -     mov r10d, [r9+4]
+0000003f  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata1 -4
+00000046  ba 04 00 00 00                                  -     mov edx, 4
+0000004b  4c 8d 05 00 00 00 00                            -     lea r8, [rip]  # reloc X86CallPCRel4 .Ldata2 -4
+00000052  41 b9 1b 00 00 00                               -     mov r9d, 0x1b
+00000058  44 89 5c 24 20                                  -     mov [rsp+0x20], r11d
+0000005d  44 89 54 24 28                                  -     mov [rsp+0x28], r10d
+00000062  49 bb 00 00 00 00 00 00 00 00                   -     mov r11, 0  # reloc Abs8 velo_frame_push +0
+0000006c  41 ff d3                                        -     call r11
+0000006f  b9 01 00 00 00                                @0000   mov ecx, 1
+00000074  48 33 f6                                      @0001   xor rsi, rsi
+00000077  49 bb 00 00 00 00 00 00 00 00                 @0002   mov r11, 0  # reloc Abs8 velo_dict_new +0
+00000081  48 89 f2                                      @0002   mov rdx, rsi
+00000084  41 ff d3                                      @0002   call r11
+00000087  49 89 c4                                      @0002   mov r12, rax
+0000008a  49 bb 00 00 00 00 00 00 00 00                 @0005   mov r11, 0  # reloc Abs8 velo_std_input_int +0
+00000094  41 ff d3                                      @0005   call r11
+00000097  48 89 c7                                      @0005   mov rdi, rax
+0000009a  48 3b f7                                        -     cmp rsi, rdi
+0000009d  0f 8c 78 01 00 00                               -     jl 0x21b
+000000a3  48 ba 00 00 00 00 00 00 00 00                 @005f   mov rdx, 0  # reloc Abs8 velo_dict_len +0
+000000ad  4c 89 e1                                      @005f   mov rcx, r12
+000000b0  ff d2                                         @005f   call rdx
+000000b2  49 89 c5                                      @005f   mov r13, rax
+000000b5  48 ba 00 00 00 00 00 00 00 00                 @0061   mov rdx, 0  # reloc Abs8 velo_arc_retain +0
+000000bf  4c 89 e1                                      @0061   mov rcx, r12
+000000c2  ff d2                                         @0061   call rdx
+000000c4  48 ba 00 00 00 00 00 00 00 00                 @0063   mov rdx, 0  # reloc Abs8 velo_dict_len +0
+000000ce  4c 89 e1                                      @0063   mov rcx, r12
+000000d1  ff d2                                         @0063   call rdx
+000000d3  48 33 f6                                        -     xor rsi, rsi
+000000d6  48 8d 7c 24 38                                @0064   lea rdi, [rsp+0x38]
+000000db  48 c7 07 00 00 00 00                          @0066   mov qword ptr [rdi], 0
+000000e2  4c 89 eb                                      @0066   mov rbx, r13
+000000e5  49 89 c5                                      @0066   mov r13, rax
+000000e8  49 3b f5                                        -     cmp rsi, r13
+000000eb  0f 8c 74 00 00 00                               -     jl 0x165
+000000f1  48 be 00 00 00 00 00 00 00 00                 @007d   mov rsi, 0  # reloc Abs8 velo_arc_release +0
+000000fb  4c 89 e1                                      @007d   mov rcx, r12
+000000fe  ff d6                                         @007d   call rsi
+00000100  48 33 ff                                        -     xor rdi, rdi
+00000103  48 be 00 00 00 00 00 00 00 00                 @007f   mov rsi, 0  # reloc Abs8 velo_print_word +0
+0000010d  48 89 d9                                      @007f   mov rcx, rbx
+00000110  48 89 fa                                      @007f   mov rdx, rdi
+00000113  ff d6                                         @007f   call rsi
+00000115  48 be 00 00 00 00 00 00 00 00                 @0082   mov rsi, 0  # reloc Abs8 velo_arc_release +0
+0000011f  4c 89 e1                                      @0082   mov rcx, r12
+00000122  ff d6                                         @0082   call rsi
+00000124  48 be 00 00 00 00 00 00 00 00                   -     mov rsi, 0  # reloc Abs8 velo_frame_pop +0
+0000012e  ff d6                                           -     call rsi
+00000130  48 89 f8                                        -     mov rax, rdi
+00000133  48 8b 5c 24 50                                  -     mov rbx, [rsp+0x50]
+00000138  48 8b 74 24 58                                  -     mov rsi, [rsp+0x58]
+0000013d  48 8b 7c 24 60                                  -     mov rdi, [rsp+0x60]
+00000142  4c 8b 64 24 68                                  -     mov r12, [rsp+0x68]
+00000147  4c 8b 6c 24 70                                  -     mov r13, [rsp+0x70]
+0000014c  4c 8b 74 24 78                                  -     mov r14, [rsp+0x78]
+00000151  4c 8b bc 24 80 00 00 00                         -     mov r15, [rsp+0x80]
+00000159  48 81 c4 90 00 00 00                            -     add rsp, 0x90
+00000160  48 89 ec                                        -     mov rsp, rbp
+00000163  5d                                              -     pop rbp
+00000164  c3                                              -     ret
+00000165  4c 8d 7c 24 40                                @0067   lea r15, [rsp+0x40]
+0000016a  4c 8d 74 24 48                                @0068   lea r14, [rsp+0x48]
+0000016f  49 ba 00 00 00 00 00 00 00 00                 @006e   mov r10, 0  # reloc Abs8 velo_dict_next +0
+00000179  4c 89 e1                                      @006e   mov rcx, r12
+0000017c  48 89 fa                                      @006e   mov rdx, rdi
+0000017f  4d 89 f8                                      @006e   mov r8, r15
+00000182  4d 89 f1                                      @006e   mov r9, r14
+00000185  41 ff d2                                      @006e   call r10
+00000188  85 c0                                           -     test eax, eax
+0000018a  0f 85 36 03 00 00                               -     jne 0x4c6
+00000190  49 8b 0f                                      @0074   mov rcx, [r15]
+00000193  49 8b 06                                      @0075   mov rax, [r14]
+00000196  49 89 c7                                      @0075   mov r15, rax
+00000199  49 b8 00 00 00 00 00 00 00 00                 @0076   mov r8, 0  # reloc Abs8 velo_arc_release +0
+000001a3  41 ff d0                                      @0076   call r8
+000001a6  45 33 c0                                        -     xor r8d, r8d
+000001a9  45 84 c0                                      @0078   test r8b, r8b
+000001ac  0f 85 34 03 00 00                             @0078   jne 0x4e6
+000001b2  45 33 d2                                        -     xor r10d, r10d
+000001b5  45 84 d2                                      @0078   test r10b, r10b
+000001b8  0f 85 ac 03 00 00                             @0078   jne 0x56a
+000001be  4c 89 f8                                        -     mov rax, r15
+000001c1  48 f7 2d c0 03 00 00                            -     imul qword ptr [rip+0x3c0]
+000001c8  48 c1 fa 15                                     -     sar rdx, 0x15
+000001cc  48 89 d0                                        -     mov rax, rdx
+000001cf  48 c1 e8 3f                                     -     shr rax, 0x3f
+000001d3  48 03 c2                                        -     add rax, rdx
+000001d6  48 69 c8 93 96 98 00                            -     imul rcx, rax, 0x989693
+000001dd  4c 89 f8                                        -     mov rax, r15
+000001e0  48 2b c1                                        -     sub rax, rcx
+000001e3  48 f7 e8                                      @0079   imul rax
+000001e6  0f 90 c1                                      @0079   seto cl
+000001e9  84 c9                                         @0079   test cl, cl
+000001eb  0f 85 79 03 00 00                             @0079   jne 0x56a
+000001f1  48 89 d9                                        -     mov rcx, rbx
+000001f4  48 03 c8                                      @007a   add rcx, rax
+000001f7  0f 90 c2                                      @007a   seto dl
+000001fa  84 d2                                         @007a   test dl, dl
+000001fc  0f 85 68 03 00 00                             @007a   jne 0x56a
+00000202  48 83 c6 01                                   @007c   add rsi, 1
+00000206  41 0f 90 c2                                   @007c   seto r10b
+0000020a  45 84 d2                                      @007c   test r10b, r10b
+0000020d  0f 85 57 03 00 00                             @007c   jne 0x56a
+00000213  48 89 cb                                        -     mov rbx, rcx
+00000216  e9 cd fe ff ff                                  -     jmp 0xe8
+0000021b  48 ba 00 00 00 00 00 00 00 00                 @0084   mov rdx, 0  # reloc Abs8 velo_std_input_token +0
+00000225  ff d2                                         @0084   call rdx
+00000227  48 89 c3                                      @0084   mov rbx, rax
+0000022a  48 ba 00 00 00 00 00 00 00 00                 @0013   mov rdx, 0  # reloc Abs8 velo_arc_retain +0
+00000234  48 89 d9                                      @0013   mov rcx, rbx
+00000237  ff d2                                         @0013   call rdx
+00000239  48 ba 00 00 00 00 00 00 00 00                 @0015   mov rdx, 0  # reloc Abs8 velo_str_len +0
+00000243  48 89 d9                                      @0015   mov rcx, rbx
+00000246  ff d2                                         @0015   call rdx
+00000248  48 83 f8 08                                     -     cmp rax, 8
+0000024c  0f 82 ae 02 00 00                               -     jb 0x500
+00000252  48 33 d2                                        -     xor rdx, rdx
+00000255  41 b8 08 00 00 00                               -     mov r8d, 8
+0000025b  49 bb 00 00 00 00 00 00 00 00                 @001d   mov r11, 0  # reloc Abs8 velo_str_slice +0
+00000265  48 89 d9                                      @001d   mov rcx, rbx
+00000268  41 ff d3                                      @001d   call r11
+0000026b  48 85 c0                                        -     test rax, rax
+0000026e  49 89 c5                                        -     mov r13, rax
+00000271  0f 84 a4 02 00 00                               -     je 0x51b
+00000277  48 ba 00 00 00 00 00 00 00 00                 @0021   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+00000281  48 89 d9                                      @0021   mov rcx, rbx
+00000284  ff d2                                         @0021   call rdx
+00000286  48 ba 00 00 00 00 00 00 00 00                 @0022   mov rdx, 0  # reloc Abs8 velo_arc_retain +0
+00000290  48 89 d9                                      @0022   mov rcx, rbx
+00000293  ff d2                                         @0022   call rdx
+00000295  48 ba 00 00 00 00 00 00 00 00                 @0024   mov rdx, 0  # reloc Abs8 velo_str_len +0
+0000029f  48 89 d9                                      @0024   mov rcx, rbx
+000002a2  ff d2                                         @0024   call rdx
+000002a4  48 83 f8 09                                     -     cmp rax, 9
+000002a8  49 89 c0                                        -     mov r8, rax
+000002ab  0f 82 84 02 00 00                               -     jb 0x535
+000002b1  ba 09 00 00 00                                  -     mov edx, 9
+000002b6  49 ba 00 00 00 00 00 00 00 00                 @002b   mov r10, 0  # reloc Abs8 velo_str_slice +0
+000002c0  48 89 d9                                      @002b   mov rcx, rbx
+000002c3  41 ff d2                                      @002b   call r10
+000002c6  48 85 c0                                        -     test rax, rax
+000002c9  49 89 c7                                        -     mov r15, rax
+000002cc  0f 84 7e 02 00 00                               -     je 0x550
+000002d2  48 ba 00 00 00 00 00 00 00 00                 @002f   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+000002dc  48 89 d9                                      @002f   mov rcx, rbx
+000002df  ff d2                                         @002f   call rdx
+000002e1  48 b8 00 00 00 00 00 00 00 00                 @0085   mov rax, 0  # reloc Abs8 velo_std_str_parse_int +0
+000002eb  4c 89 f9                                      @0085   mov rcx, r15
+000002ee  ff d0                                         @0085   call rax
+000002f0  49 89 c6                                      @0085   mov r14, rax
+000002f3  48 b8 00 00 00 00 00 00 00 00                 @0031   mov rax, 0  # reloc Abs8 velo_arc_release +0
+000002fd  4c 89 f9                                      @0031   mov rcx, r15
+00000300  ff d0                                         @0031   call rax
+00000302  4c 89 f0                                      @0031   mov rax, r14
+00000305  48 8b 48 10                                   @0032   mov rcx, [rax+0x10]
+00000309  48 83 f9 01                                     -     cmp rcx, 1
+0000030d  0f 84 fa 00 00 00                               -     je 0x40d
+00000313  48 8b 70 18                                   @0035   mov rsi, [rax+0x18]
+00000317  49 89 c6                                      @0035   mov r14, rax
+0000031a  48 ba 00 00 00 00 00 00 00 00                 @0036   mov rdx, 0  # reloc Abs8 velo_arc_retain +0
+00000324  48 89 f1                                      @0036   mov rcx, rsi
+00000327  ff d2                                         @0036   call rdx
+00000329  48 ba 00 00 00 00 00 00 00 00                 @0037   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+00000333  4c 89 f1                                      @0037   mov rcx, r14
+00000336  ff d2                                         @0037   call rdx
+00000338  48 ba 00 00 00 00 00 00 00 00                 @0038   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+00000342  4c 89 e9                                      @0038   mov rcx, r13
+00000345  ff d2                                         @0038   call rdx
+00000347  48 ba 00 00 00 00 00 00 00 00                 @0039   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+00000351  48 89 d9                                      @0039   mov rcx, rbx
+00000354  ff d2                                         @0039   call rdx
+00000356  49 b8 00 00 00 00 00 00 00 00                 @0054   mov r8, 0  # reloc Abs8 velo_arc_retain +0
+00000360  48 89 f1                                      @0054   mov rcx, rsi
+00000363  41 ff d0                                      @0054   call r8
+00000366  49 b8 00 00 00 00 00 00 00 00                 @0055   mov r8, 0  # reloc Abs8 velo_arc_retain +0
+00000370  48 89 f1                                      @0055   mov rcx, rsi
+00000373  41 ff d0                                      @0055   call r8
+00000376  ba 05 00 00 00                                @0056   mov edx, 5
+0000037b  49 b8 00 00 00 00 00 00 00 00                 @0057   mov r8, 0  # reloc Abs8 velo_print_word +0
+00000385  48 89 f1                                      @0057   mov rcx, rsi
+00000388  41 ff d0                                      @0057   call r8
+0000038b  49 b8 00 00 00 00 00 00 00 00                 @0059   mov r8, 0  # reloc Abs8 velo_arc_release +0
+00000395  48 89 f1                                      @0059   mov rcx, rsi
+00000398  41 ff d0                                      @0059   call r8
+0000039b  49 b8 00 00 00 00 00 00 00 00                 @005b   mov r8, 0  # reloc Abs8 velo_arc_release +0
+000003a5  48 89 f1                                      @005b   mov rcx, rsi
+000003a8  41 ff d0                                      @005b   call r8
+000003ab  49 b8 00 00 00 00 00 00 00 00                 @005c   mov r8, 0  # reloc Abs8 velo_arc_release +0
+000003b5  48 89 f1                                      @005c   mov rcx, rsi
+000003b8  41 ff d0                                      @005c   call r8
+000003bb  49 b8 00 00 00 00 00 00 00 00                 @005d   mov r8, 0  # reloc Abs8 velo_arc_release +0
+000003c5  4c 89 e1                                      @005d   mov rcx, r12
+000003c8  41 ff d0                                      @005d   call r8
+000003cb  49 b8 00 00 00 00 00 00 00 00                   -     mov r8, 0  # reloc Abs8 velo_frame_pop +0
+000003d5  41 ff d0                                        -     call r8
+000003d8  48 33 c0                                        -     xor rax, rax
+000003db  48 8b 5c 24 50                                  -     mov rbx, [rsp+0x50]
+000003e0  48 8b 74 24 58                                  -     mov rsi, [rsp+0x58]
+000003e5  48 8b 7c 24 60                                  -     mov rdi, [rsp+0x60]
+000003ea  4c 8b 64 24 68                                  -     mov r12, [rsp+0x68]
+000003ef  4c 8b 6c 24 70                                  -     mov r13, [rsp+0x70]
+000003f4  4c 8b 74 24 78                                  -     mov r14, [rsp+0x78]
+000003f9  4c 8b bc 24 80 00 00 00                         -     mov r15, [rsp+0x80]
+00000401  48 81 c4 90 00 00 00                            -     add rsp, 0x90
+00000408  48 89 ec                                        -     mov rsp, rbp
+0000040b  5d                                              -     pop rbp
+0000040c  c3                                              -     ret
+0000040d  48 89 c1                                        -     mov rcx, rax
+00000410  4c 8b 41 18                                   @003a   mov r8, [rcx+0x18]
+00000414  4d 89 c7                                      @003a   mov r15, r8
+00000417  49 b9 00 00 00 00 00 00 00 00                 @003b   mov r9, 0  # reloc Abs8 velo_arc_release +0
+00000421  41 ff d1                                      @003b   call r9
+00000424  4c 8d 74 24 30                                @003e   lea r14, [rsp+0x30]
+00000429  49 b9 00 00 00 00 00 00 00 00                 @003f   mov r9, 0  # reloc Abs8 velo_dict_get +0
+00000433  4c 89 e1                                      @003f   mov rcx, r12
+00000436  4c 89 ea                                      @003f   mov rdx, r13
+00000439  4d 89 f0                                      @003f   mov r8, r14
+0000043c  41 ff d1                                      @003f   call r9
+0000043f  4c 63 c8                                      @003f   movsxd r9, eax
+00000442  4d 85 c9                                        -     test r9, r9
+00000445  0f 85 31 00 00 00                               -     jne 0x47c
+0000044b  4d 8b 06                                      @0042   mov r8, [r14]
+0000044e  4d 89 c1                                      @0042   mov r9, r8
+00000451  4d 89 f8                                      @0042   mov r8, r15
+00000454  4d 03 c8                                      @0045   add r9, r8
+00000457  4d 89 c8                                      @0045   mov r8, r9
+0000045a  0f 90 c0                                      @0045   seto al
+0000045d  84 c0                                         @0045   test al, al
+0000045f  0f 85 05 01 00 00                             @0045   jne 0x56a
+00000465  48 b8 00 00 00 00 00 00 00 00                 @0046   mov rax, 0  # reloc Abs8 velo_dict_insert +0
+0000046f  4c 89 e1                                      @0046   mov rcx, r12
+00000472  4c 89 ea                                      @0046   mov rdx, r13
+00000475  ff d0                                         @0046   call rax
+00000477  e9 16 00 00 00                                  -     jmp 0x492
+0000047c  4d 89 f8                                        -     mov r8, r15
+0000047f  49 b9 00 00 00 00 00 00 00 00                 @004c   mov r9, 0  # reloc Abs8 velo_dict_insert +0
+00000489  4c 89 e1                                      @004c   mov rcx, r12
+0000048c  4c 89 ea                                      @004c   mov rdx, r13
+0000048f  41 ff d1                                      @004c   call r9
+00000492  48 ba 00 00 00 00 00 00 00 00                 @0050   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+0000049c  4c 89 e9                                      @0050   mov rcx, r13
+0000049f  ff d2                                         @0050   call rdx
+000004a1  48 ba 00 00 00 00 00 00 00 00                 @0051   mov rdx, 0  # reloc Abs8 velo_arc_release +0
+000004ab  48 89 d9                                      @0051   mov rcx, rbx
+000004ae  ff d2                                         @0051   call rdx
+000004b0  48 83 c6 01                                   @0053   add rsi, 1
+000004b4  41 0f 90 c1                                   @0053   seto r9b
+000004b8  45 84 c9                                      @0053   test r9b, r9b
+000004bb  0f 85 a9 00 00 00                             @0053   jne 0x56a
+000004c1  e9 d4 fb ff ff                                  -     jmp 0x9a
+000004c6  48 8d 0d 00 00 00 00                          @0071   lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata5 -4
+000004cd  ba 26 00 00 00                                @0072   mov edx, 0x26
+000004d2  49 b8 00 00 00 00 00 00 00 00                 @0073   mov r8, 0  # reloc Abs8 velo_panic +0
+000004dc  41 ff d0                                      @0073   call r8
+000004df  0f 0b                                           -     ud2
+000004e1  e9 84 00 00 00                                  -     jmp 0x56a
+000004e6  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata6 -4
+000004ed  ba 18 00 00 00                                  -     mov edx, 0x18
+000004f2  48 bf 00 00 00 00 00 00 00 00                   -     mov rdi, 0  # reloc Abs8 velo_panic +0
+000004fc  ff d7                                           -     call rdi
+000004fe  0f 0b                                           -     ud2
+00000500  48 8d 0d 00 00 00 00                          @0028   lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata4 -4
+00000507  ba 14 00 00 00                                @0029   mov edx, 0x14
+0000050c  49 b9 00 00 00 00 00 00 00 00                 @001c   mov r9, 0  # reloc Abs8 velo_panic +0
+00000516  41 ff d1                                      @001c   call r9
+00000519  0f 0b                                           -     ud2
+0000051b  48 8d 0d 00 00 00 00                          @002c   lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata3 -4
+00000522  ba 1c 00 00 00                                @002d   mov edx, 0x1c
+00000527  48 bf 00 00 00 00 00 00 00 00                 @0020   mov rdi, 0  # reloc Abs8 velo_panic +0
+00000531  ff d7                                         @0020   call rdi
+00000533  0f 0b                                           -     ud2
+00000535  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata4 -4
+0000053c  ba 14 00 00 00                                  -     mov edx, 0x14
+00000541  49 b8 00 00 00 00 00 00 00 00                 @002a   mov r8, 0  # reloc Abs8 velo_panic +0
+0000054b  41 ff d0                                      @002a   call r8
+0000054e  0f 0b                                           -     ud2
+00000550  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata3 -4
+00000557  ba 1c 00 00 00                                  -     mov edx, 0x1c
+0000055c  48 be 00 00 00 00 00 00 00 00                 @002e   mov rsi, 0  # reloc Abs8 velo_panic +0
+00000566  ff d6                                         @002e   call rsi
+00000568  0f 0b                                           -     ud2
+0000056a  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata7 -4
+00000571  ba 10 00 00 00                                  -     mov edx, 0x10
+00000576  48 be 00 00 00 00 00 00 00 00                   -     mov rsi, 0  # reloc Abs8 velo_panic +0
+00000580  ff d6                                           -     call rsi
+00000582  0f 0b                                           -     ud2
# +00000584..+00000590  not decoded (data, padding or unreachable)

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

