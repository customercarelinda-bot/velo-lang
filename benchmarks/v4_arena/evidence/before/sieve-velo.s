# Velo target x86_64-pc-windows-msvc Native [sse3, ssse3, cmpxchg16b, sse41, sse42, avx, avx2, fma, popcnt, bmi1, bmi2, lzcnt]
# Velo function main
# source benchmarks/v4_arena/sieve.vl:35:1
velo_fn_0d6e4079e36703ebd37c00722f5891d28b0e2811dc114b129215123adcce3605:
  pushq %rbp
  unwind PushFrameRegs { offset_upward_to_caller_sp: 16 }
  movq %rsp, %rbp
  unwind DefineNewFrame { offset_upward_to_caller_sp: 16, offset_downward_to_clobbers: 0 }
  subq $0x30, %rsp
block0:
  load_ext_name userextname2+0, %r9
  movl (%r9), %r11d
  movl 4(%r9), %r10d
  load_ext_name userextname0+0, %rcx
  movl $0x4, %edx
  load_ext_name userextname1+0, %r8
  movl $0x1c, %r9d
  movl %r11d, 0x20(%rsp)
  movl %r10d, 0x28(%rsp)
  load_ext_name userextname3+0, %r11
  call    *%r11
  load_ext_name userextname4+0, %r11
  call    *%r11
  movq %rax, %rcx
  call    User(userextname5)
  load_ext_name userextname6+0, %r11
  call    *%r11
  uninit  %rax
  xorq %rax, %rax
  addq $0x30, %rsp
  movq %rbp, %rsp
  popq %rbp
  retq

# 116 bytes before relocation, function-relative offsets
# @0003  +0046..+0056 49 bb 00 00 00 00 00 00 00 00 41 ff d3 48 89 c1
# @0001  +0056..+005b e8 00 00 00 00
# @0002  +0068..+006b 48 33 c0
# x86-64 disassembly (Intel, before relocation)
# offset   bytes                                         SSA     instruction
+00000000  55                                              -     push rbp
+00000001  48 89 e5                                        -     mov rbp, rsp
+00000004  48 83 ec 30                                     -     sub rsp, 0x30
+00000008  4c 8d 0d 00 00 00 00                            -     lea r9, [rip]  # reloc X86CallPCRel4 velo_fn_0d6e4079e36703ebd37c00722f5891d28b0e2811dc114b129215123adcce3605_location -4
+0000000f  45 8b 19                                        -     mov r11d, [r9]
+00000012  45 8b 51 04                                     -     mov r10d, [r9+4]
+00000016  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata1 -4
+0000001d  ba 04 00 00 00                                  -     mov edx, 4
+00000022  4c 8d 05 00 00 00 00                            -     lea r8, [rip]  # reloc X86CallPCRel4 .Ldata2 -4
+00000029  41 b9 1c 00 00 00                               -     mov r9d, 0x1c
+0000002f  44 89 5c 24 20                                  -     mov [rsp+0x20], r11d
+00000034  44 89 54 24 28                                  -     mov [rsp+0x28], r10d
+00000039  49 bb 00 00 00 00 00 00 00 00                   -     mov r11, 0  # reloc Abs8 velo_frame_push +0
+00000043  41 ff d3                                        -     call r11
+00000046  49 bb 00 00 00 00 00 00 00 00                 @0003   mov r11, 0  # reloc Abs8 velo_std_input_int +0
+00000050  41 ff d3                                      @0003   call r11
+00000053  48 89 c1                                      @0003   mov rcx, rax
+00000056  e8 00 00 00 00                                @0001   call velo_fn_5a172caa58af1ab87b4e18ce7ff44a4b16458108d697b84a72ff1f23b98bf5de  # reloc X86CallPCRel4 velo_fn_5a172caa58af1ab87b4e18ce7ff44a4b16458108d697b84a72ff1f23b98bf5de -4
+0000005b  49 bb 00 00 00 00 00 00 00 00                   -     mov r11, 0  # reloc Abs8 velo_frame_pop +0
+00000065  41 ff d3                                        -     call r11
+00000068  48 33 c0                                      @0002   xor rax, rax
+0000006b  48 83 c4 30                                     -     add rsp, 0x30
+0000006f  48 89 ec                                        -     mov rsp, rbp
+00000072  5d                                              -     pop rbp
+00000073  c3                                              -     ret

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

# Velo function sieve
# source benchmarks/v4_arena/sieve.vl:4:1
velo_fn_5a172caa58af1ab87b4e18ce7ff44a4b16458108d697b84a72ff1f23b98bf5de:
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
  movq %rcx, %rsi
  load_ext_name userextname2+0, %rax
  movl (%rax), %edi
  movl 4(%rax), %eax
  load_ext_name userextname0+0, %rcx
  movl $0x5, %edx
  load_ext_name userextname1+0, %r8
  movl $0x1c, %r9d
  movl %edi, 0x20(%rsp)
  movl %eax, 0x28(%rsp)
  load_ext_name userextname3+0, %r10
  call    *%r10
  load_ext_name userextname4+0, %rcx
  call    *%rcx
  movq %rax, <offset:1>+0x18(%rsp)
  movq %rsi, %rax
  addq $0x1, %rax
  seto %dl
  testb %dl, %dl
  jnz     label1; j label2
block2:
  uninit  %r9
  xorl %r9d, %r9d
  testb %r9b, %r9b
  jnz     label3; j label4
block4:
  uninit  %rdi
  xorl %edi, %edi
  testb %dil, %dil
  jnz     label5; j label6
block6:
  movq %rax, %rcx
  shrq $0x3f, %rcx
  leaq (%rax, %rcx), %r13
  sarq $1, %r13
  movq %r13, %rax
  addq $0x3f, %rax
  seto %dl
  testb %dl, %dl
  jnz     label7; j label8
block8:
  uninit  %r9
  xorl %r9d, %r9d
  testb %r9b, %r9b
  jnz     label9; j label10
block10:
  uninit  %rdi
  xorl %edi, %edi
  testb %dil, %dil
  jnz     label11; j label12
block12:
  uninit  %rcx
  xorq %rcx, %rcx
  movq %rax, %rdx
  sarq $0x5, %rdx
  shrq $0x3a, %rdx
  leaq (%rax, %rdx), %rdx
  sarq $0x6, %rdx
  load_ext_name userextname5+0, %r8
  call    *%r8
  testq %rax, %rax
  movq %rax, %r9
  jnz     label14; j label13
block14:
  movl $0x3, %r14d
  jmp     label15
block15:
  movq %r14, %rax
  imulq %r14 ;; implicit: %rax, %rdx
  seto %dil
  testb %dil, %dil
  jnz     label16; j label17
block17:
  cmpq %rsi, %rax
  movq %rax, <offset:1>+0x10(%rsp)
  jle     label53; j label18
block18:
  jmp     label19
block19:
  cmpq $0x2, %rsi
  jnl     label21; j label20
block20:
  uninit  %rcx
  xorq %rcx, %rcx
  movq %rcx, %rbx
  movq %r9, %rdi
  movq %rcx, %r13
  jmp     label22
block21:
  movl $0x1, %ecx
  movq %rcx, %rbx
  movl $0x2, %ecx
  movq %rcx, %r13
  movq %r9, %rdi
  jmp     label22
block22:
  movq 0x10(%rdi), %r12
  uninit  %r15
  xorq %r15, %r15
  jmp     label23
block23:
  cmpq %r12, %r15
  jl      label26; j label24
block24:
  jmp     label25
block25:
  uninit  %rsi
  xorq %rsi, %rsi
  load_ext_name userextname14+0, %r8
  movq %rbx, %rcx
  movq %rsi, %rdx
  call    *%r8
  load_ext_name userextname14+0, %r8
  movq %r13, %rcx
  movq %rsi, %rdx
  call    *%r8
  load_ext_name userextname15+0, %rdx
  movq <offset:1>+0x18(%rsp), %rcx
  call    *%rdx
  load_ext_name userextname16+0, %rcx
  call    *%rcx
  movq %rsi, %rax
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
block26:
  jmp     label27
block27:
  load_ext_name userextname6+0, %r8
  movq %rdi, %rcx
  movq %r15, %rdx
  call    *%r8
  load_ext_name userextname11+0, %r8
  movq %rax, %rcx
  call    *%r8
  movq %rax, %rcx
  jmp     label28
block28:
  testq %rcx, %rcx
  movq %rcx, <offset:1>+(%rsp)
  jnz     label34; j label29
block29:
  jmp     label30
block30:
  jmp     label31
block31:
  addq $0x1, %r15
  seto %al
  testb %al, %al
  jnz     label32; j label33
block33:
  jmp     label23
block34:
  load_ext_name userextname12+0, %r8
  movq <offset:1>+(%rsp), %rcx
  call    *%r8
  movq %rax, <offset:1>+8(%rsp)
  movq %r15, %rax
  imulq (%rip) ;; implicit: %rax, %rdx
  movq %rax, %rcx
  seto %r9b
  testb %r9b, %r9b
  jnz     label35; j label36
block36:
  movl $0x2, %eax
  movq <offset:1>+8(%rsp), %r9
  imulq %r9 ;; implicit: %rax, %rdx
  seto %r11b
  testb %r11b, %r11b
  jnz     label37; j label38
block38:
  addq %rax, %rcx
  seto %al
  testb %al, %al
  jnz     label39; j label40
block40:
  addq $0x1, %rcx
  seto %dl
  testb %dl, %dl
  jnz     label41; j label42
block42:
  cmpq $0x1, %rcx
  setg %r10b
  movzbq %r10b, %r9
  cmpq $0x1, %rcx
  jnle    label44; j label43
block43:
  jmp     label45
block44:
  cmpq %rsi, %rcx
  setle %al
  movzbq %al, %r9
  jmp     label45
block45:
  testq %r9, %r9
  jnz     label47; j label46
block46:
  movq %r13, %r14
  jmp     label52
block47:
  addq $0x1, %rbx
  seto %r10b
  testb %r10b, %r10b
  jnz     label48; j label49
block49:
  movq %r13, %r14
  addq %rcx, %r14
  seto %al
  testb %al, %al
  jnz     label50; j label51
block51:
  jmp     label52
block52:
  movl $0x1, %ecx
  load_ext_name userextname7+0, %r8
  movq <offset:1>+8(%rsp), %rdx
  call    *%r8
  load_ext_name userextname13+0, %r8
  movq <offset:1>+(%rsp), %rcx
  movq %rax, %rdx
  call    *%r8
  movq %rax, %rcx
  movq %r14, %r13
  jmp     label28
block53:
  movq %r9, %rdi
  uninit  %r8
  xorl %r8d, %r8d
  testb %r8b, %r8b
  jnz     label54; j label55
block55:
  uninit  %r11
  xorl %r11d, %r11d
  testb %r11b, %r11b
  jnz     label56; j label57
block57:
  uninit  %rcx
  xorl %ecx, %ecx
  testb %cl, %cl
  jnz     label58; j label59
block59:
  uninit  %r8
  xorl %r8d, %r8d
  testb %r8b, %r8b
  jnz     label60; j label61
block61:
  jmp     label62
block62:
  movq %r14, %rax
  shrq $0x3f, %rax
  leaq (%r14, %rax), %r9
  movq %r9, %rdx
  sarq $1, %rdx
  sarq $0x6, %r9
  shrq $0x3a, %r9
  leaq (%rdx, %r9), %r15
  movq %rdx, %rbx
  movq %r15, %rdx
  sarq $0x6, %rdx
  load_ext_name userextname6+0, %rax
  movq %rdi, %rcx
  call    *%rax
  movq %rax, %r12
  uninit  %rcx
  xorl %ecx, %ecx
  testb %cl, %cl
  jnz     label63; j label64
block64:
  uninit  %rcx
  xorl %ecx, %ecx
  testb %cl, %cl
  jnz     label65; j label66
block66:
  movl $0x1, %ecx
  andq $0xffffffffffffffc0, %r15
  movq %rbx, %rdx
  subq %r15, %rdx
  load_ext_name userextname7+0, %r9
  call    *%r9
  load_ext_name userextname8+0, %r9
  movq %r12, %rcx
  movq %rax, %rdx
  call    *%r9
  testq %rax, %rax
  jz      label68; j label67
block67:
  jmp     label76
block68:
  uninit  %rax
  xorl %eax, %eax
  testb %al, %al
  jnz     label69; j label70
block70:
  uninit  %rcx
  xorl %ecx, %ecx
  testb %cl, %cl
  jnz     label71; j label72
block72:
  movq <offset:1>+0x10(%rsp), %rax
  movq %rax, %r9
  shrq $0x3f, %r9
  leaq (%rax, %r9), %rbx
  sarq $1, %rbx
  jmp     label73
block73:
  cmpq %r13, %rbx
  jl      label79; j label74
block74:
  jmp     label75
block75:
  jmp     label76
block76:
  addq $0x2, %r14
  seto %cl
  testb %cl, %cl
  jnz     label77; j label78
block78:
  movq %rdi, %r9
  jmp     label15
block79:
  uninit  %r9
  xorl %r9d, %r9d
  testb %r9b, %r9b
  jnz     label80; j label81
block81:
  uninit  %rax
  xorl %eax, %eax
  testb %al, %al
  jnz     label82; j label83
block83:
  jmp     label84
block84:
  movq %rbx, %rcx
  sarq $0x5, %rcx
  shrq $0x3a, %rcx
  leaq (%rbx, %rcx), %r15
  movq %r15, %rdx
  sarq $0x6, %rdx
  movq %rdx, %r12
  load_ext_name userextname6+0, %r8
  movq %rdi, %rcx
  call    *%r8
  movq %rax, <offset:1>+(%rsp)
  uninit  %rdx
  xorl %edx, %edx
  testb %dl, %dl
  jnz     label85; j label86
block86:
  uninit  %r10
  xorl %r10d, %r10d
  testb %r10b, %r10b
  jnz     label87; j label88
block88:
  movl $0x1, %ecx
  andq $0xffffffffffffffc0, %r15
  movq %rbx, %rdx
  subq %r15, %rdx
  load_ext_name userextname7+0, %rax
  call    *%rax
  load_ext_name userextname9+0, %r8
  movq <offset:1>+(%rsp), %rcx
  movq %rax, %rdx
  call    *%r8
  jmp     label89
block89:
  load_ext_name userextname10+0, %r9
  movq %r12, %rdx
  movq %rax, %r8
  movq %rdi, %rcx
  call    *%r9
  addq %r14, %rbx
  seto %cl
  testb %cl, %cl
  jnz     label90; j label91
block91:
  jmp     label73
block1:
  jmp     label93
block3:
  jmp     label92
block5:
  jmp     label93
block7:
  jmp     label93
block9:
  jmp     label92
block11:
  jmp     label93
block13:
  load_ext_name userextname17+0, %rcx
  movl $0x1d, %edx
  load_ext_name userextname18+0, %r8
  call    *%r8
  ud2
block16:
  jmp     label93
block32:
  jmp     label93
block35:
  jmp     label93
block37:
  jmp     label93
block39:
  jmp     label93
block41:
  jmp     label93
block48:
  jmp     label93
block50:
  jmp     label93
block54:
  jmp     label92
block56:
  jmp     label93
block58:
  jmp     label92
block60:
  jmp     label93
block63:
  jmp     label92
block65:
  jmp     label93
block69:
  jmp     label92
block71:
  jmp     label93
block77:
  jmp     label93
block80:
  jmp     label92
block82:
  jmp     label93
block85:
  jmp     label92
block87:
  jmp     label93
block90:
  jmp     label93
block92:
  load_ext_name userextname19+0, %rcx
  movl $0x18, %edx
  load_ext_name userextname18+0, %r9
  call    *%r9
  ud2
block93:
  load_ext_name userextname20+0, %rcx
  movl $0x10, %edx
  load_ext_name userextname18+0, %r11
  call    *%r11
  ud2

# 1336 bytes before relocation, function-relative offsets
# @00b0  +006e..+0082 48 b9 00 00 00 00 00 00 00 00 ff d1 48 89 44 24 48 48 89 f0
# @0002  +0082..+0091 48 83 c0 01 0f 90 c2 84 d2 0f 85 81 04 00 00
# @0004  +0094..+009d 45 84 c9 0f 85 5a 04 00 00
# @0004  +009f..+00a8 40 84 ff 0f 85 6a 04 00 00
# @0007  +00b9..+00c8 48 83 c0 3f 0f 90 c2 84 d2 0f 85 4a 04 00 00
# @0009  +00cb..+00d4 45 84 c9 0f 85 23 04 00 00
# @0009  +00d6..+00df 40 84 ff 0f 85 33 04 00 00
# @000a  +00f4..+0101 49 b8 00 00 00 00 00 00 00 00 41 ff d0
# @000e  +010d..+0113 41 be 03 00 00 00
# @0013  +0116..+0126 49 f7 ee 40 0f 90 c7 40 84 ff 0f 85 ec 03 00 00
# @005a  +0162..+0166 4c 8b 67 10
# @009e  +0175..+0188 49 b8 00 00 00 00 00 00 00 00 48 89 d9 48 89 f2 41 ff d0
# @00a1  +0188..+019b 49 b8 00 00 00 00 00 00 00 00 4c 89 e9 48 89 f2 41 ff d0
# @00b1  +019b..+01ac 48 ba 00 00 00 00 00 00 00 00 48 8b 4c 24 48 ff d2
# @0070  +01ed..+0200 49 b8 00 00 00 00 00 00 00 00 48 89 f9 4c 89 fa 41 ff d0
# @00ab  +0200..+0213 49 b8 00 00 00 00 00 00 00 00 48 89 c1 41 ff d0 48 89 c1
# @009c  +0221..+0230 49 83 c7 01 0f 90 c0 84 c0 0f 85 e2 02 00 00
# @00ac  +0235..+024f 49 b8 00 00 00 00 00 00 00 00 48 8b 4c 24 30 41 ff d0 48 89 44 24 38 4c 89 f8
# @0081  +024f..+0266 48 f7 2d da 02 00 00 48 89 c1 41 0f 90 c1 45 84 c9 0f 85 ac 02 00 00
# @0083  +0270..+0280 49 f7 e9 41 0f 90 c3 45 84 db 0f 85 92 02 00 00
# @0084  +0280..+028e 48 03 c8 0f 90 c0 84 c0 0f 85 84 02 00 00
# @0086  +028e..+029d 48 83 c1 01 0f 90 c2 84 d2 0f 85 75 02 00 00
# @008d  +02a5..+02a9 4d 0f b6 ca
# @0094  +02b3..+02bd 48 3b ce 0f 9e c0 4c 0f b6 c8
# @0096  +02ce..+02df 48 83 c3 01 41 0f 90 c2 45 84 d2 0f 85 33 02 00 00
# @0097  +02e2..+02f0 4c 03 f1 0f 90 c0 84 c0 0f 85 22 02 00 00
# @00af  +02f5..+0307 49 b8 00 00 00 00 00 00 00 00 48 8b 54 24 38 41 ff d0
# @00ad  +0307..+0322 49 b8 00 00 00 00 00 00 00 00 48 8b 4c 24 30 48 89 c2 41 ff d0 48 89 c1 4d 89 f5
# @0016  +032d..+0336 45 84 c0 0f 85 c1 01 00 00
# @0016  +0339..+0342 45 84 db 0f 85 d0 01 00 00
# @001b  +0344..+034c 84 c9 0f 85 ab 01 00 00
# @001b  +034f..+0358 45 84 c0 0f 85 ba 01 00 00
# @0021  +037f..+0391 48 b8 00 00 00 00 00 00 00 00 48 89 f9 ff d0 49 89 c4
# @0025  +0393..+039b 84 c9 0f 85 5c 01 00 00
# @0025  +039d..+03a5 84 c9 0f 85 6d 01 00 00
# @00a7  +03b4..+03c1 49 b9 00 00 00 00 00 00 00 00 41 ff d1
# @00a5  +03c1..+03d4 49 b9 00 00 00 00 00 00 00 00 4c 89 e1 48 89 c2 41 ff d1
# @002c  +03df..+03e7 84 c0 0f 85 10 01 00 00
# @002c  +03e9..+03f1 84 c9 0f 85 21 01 00 00
# @004d  +040d..+041c 49 83 c6 02 0f 90 c1 84 c9 0f 85 f6 00 00 00
# @0035  +0427..+0430 45 84 c9 0f 85 c7 00 00 00
# @0035  +0432..+043a 84 c0 0f 85 d8 00 00 00
# @003c  +0453..+0468 49 b8 00 00 00 00 00 00 00 00 48 89 f9 41 ff d0 48 89 44 24 30
# @0040  +046a..+0472 84 d2 0f 85 85 00 00 00
# @0040  +0475..+047e 45 84 d2 0f 85 94 00 00 00
# @00aa  +048d..+0499 48 b8 00 00 00 00 00 00 00 00 ff d0
# @00a8  +0499..+04ae 49 b8 00 00 00 00 00 00 00 00 48 8b 4c 24 30 48 89 c2 41 ff d0
# @0049  +04ae..+04c4 49 b9 00 00 00 00 00 00 00 00 4c 89 e2 49 89 c0 48 89 f9 41 ff d1
# @004b  +04c4..+04d2 49 03 de 0f 90 c1 84 c9 0f 85 40 00 00 00
# @000b  +04d7..+04de 48 8d 0d 00 00 00 00
# @000c  +04de..+04e3 ba 1d 00 00 00
# @000d  +04e3..+04f0 49 b8 00 00 00 00 00 00 00 00 41 ff d0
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
+00000031  48 89 ce                                        -     mov rsi, rcx
+00000034  48 8d 05 00 00 00 00                            -     lea rax, [rip]  # reloc X86CallPCRel4 velo_fn_5a172caa58af1ab87b4e18ce7ff44a4b16458108d697b84a72ff1f23b98bf5de_location -4
+0000003b  8b 38                                           -     mov edi, [rax]
+0000003d  8b 40 04                                        -     mov eax, [rax+4]
+00000040  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata1 -4
+00000047  ba 05 00 00 00                                  -     mov edx, 5
+0000004c  4c 8d 05 00 00 00 00                            -     lea r8, [rip]  # reloc X86CallPCRel4 .Ldata2 -4
+00000053  41 b9 1c 00 00 00                               -     mov r9d, 0x1c
+00000059  89 7c 24 20                                     -     mov [rsp+0x20], edi
+0000005d  89 44 24 28                                     -     mov [rsp+0x28], eax
+00000061  49 ba 00 00 00 00 00 00 00 00                   -     mov r10, 0  # reloc Abs8 velo_frame_push +0
+0000006b  41 ff d2                                        -     call r10
+0000006e  48 b9 00 00 00 00 00 00 00 00                 @00b0   mov rcx, 0  # reloc Abs8 velo_region_enter +0
+00000078  ff d1                                         @00b0   call rcx
+0000007a  48 89 44 24 48                                @00b0   mov [rsp+0x48], rax
+0000007f  48 89 f0                                      @00b0   mov rax, rsi
+00000082  48 83 c0 01                                   @0002   add rax, 1
+00000086  0f 90 c2                                      @0002   seto dl
+00000089  84 d2                                         @0002   test dl, dl
+0000008b  0f 85 81 04 00 00                             @0002   jne 0x512
+00000091  45 33 c9                                        -     xor r9d, r9d
+00000094  45 84 c9                                      @0004   test r9b, r9b
+00000097  0f 85 5a 04 00 00                             @0004   jne 0x4f7
+0000009d  33 ff                                           -     xor edi, edi
+0000009f  40 84 ff                                      @0004   test dil, dil
+000000a2  0f 85 6a 04 00 00                             @0004   jne 0x512
+000000a8  48 89 c1                                        -     mov rcx, rax
+000000ab  48 c1 e9 3f                                     -     shr rcx, 0x3f
+000000af  4c 8d 2c 08                                     -     lea r13, [rax+rcx]
+000000b3  49 d1 fd                                        -     sar r13, 1
+000000b6  4c 89 e8                                        -     mov rax, r13
+000000b9  48 83 c0 3f                                   @0007   add rax, 0x3f
+000000bd  0f 90 c2                                      @0007   seto dl
+000000c0  84 d2                                         @0007   test dl, dl
+000000c2  0f 85 4a 04 00 00                             @0007   jne 0x512
+000000c8  45 33 c9                                        -     xor r9d, r9d
+000000cb  45 84 c9                                      @0009   test r9b, r9b
+000000ce  0f 85 23 04 00 00                             @0009   jne 0x4f7
+000000d4  33 ff                                           -     xor edi, edi
+000000d6  40 84 ff                                      @0009   test dil, dil
+000000d9  0f 85 33 04 00 00                             @0009   jne 0x512
+000000df  48 33 c9                                        -     xor rcx, rcx
+000000e2  48 89 c2                                        -     mov rdx, rax
+000000e5  48 c1 fa 05                                     -     sar rdx, 5
+000000e9  48 c1 ea 3a                                     -     shr rdx, 0x3a
+000000ed  48 03 d0                                        -     add rdx, rax
+000000f0  48 c1 fa 06                                     -     sar rdx, 6
+000000f4  49 b8 00 00 00 00 00 00 00 00                 @000a   mov r8, 0  # reloc Abs8 velo_region_words_filled +0
+000000fe  41 ff d0                                      @000a   call r8
+00000101  48 85 c0                                        -     test rax, rax
+00000104  49 89 c1                                        -     mov r9, rax
+00000107  0f 84 ca 03 00 00                               -     je 0x4d7
+0000010d  41 be 03 00 00 00                             @000e   mov r14d, 3
+00000113  4c 89 f0                                        -     mov rax, r14
+00000116  49 f7 ee                                      @0013   imul r14
+00000119  40 0f 90 c7                                   @0013   seto dil
+0000011d  40 84 ff                                      @0013   test dil, dil
+00000120  0f 85 ec 03 00 00                             @0013   jne 0x512
+00000126  48 3b c6                                        -     cmp rax, rsi
+00000129  48 89 44 24 40                                  -     mov [rsp+0x40], rax
+0000012e  0f 8e f3 01 00 00                               -     jle 0x327
+00000134  48 83 fe 02                                     -     cmp rsi, 2
+00000138  0f 8d 11 00 00 00                               -     jge 0x14f
+0000013e  48 33 c9                                        -     xor rcx, rcx
+00000141  48 89 cb                                        -     mov rbx, rcx
+00000144  4c 89 cf                                        -     mov rdi, r9
+00000147  49 89 cd                                        -     mov r13, rcx
+0000014a  e9 13 00 00 00                                  -     jmp 0x162
+0000014f  b9 01 00 00 00                                  -     mov ecx, 1
+00000154  48 89 cb                                        -     mov rbx, rcx
+00000157  b9 02 00 00 00                                  -     mov ecx, 2
+0000015c  49 89 cd                                        -     mov r13, rcx
+0000015f  4c 89 cf                                        -     mov rdi, r9
+00000162  4c 8b 67 10                                   @005a   mov r12, [rdi+0x10]
+00000166  4d 33 ff                                        -     xor r15, r15
+00000169  4d 3b fc                                        -     cmp r15, r12
+0000016c  0f 8c 7b 00 00 00                               -     jl 0x1ed
+00000172  48 33 f6                                        -     xor rsi, rsi
+00000175  49 b8 00 00 00 00 00 00 00 00                 @009e   mov r8, 0  # reloc Abs8 velo_print_word +0
+0000017f  48 89 d9                                      @009e   mov rcx, rbx
+00000182  48 89 f2                                      @009e   mov rdx, rsi
+00000185  41 ff d0                                      @009e   call r8
+00000188  49 b8 00 00 00 00 00 00 00 00                 @00a1   mov r8, 0  # reloc Abs8 velo_print_word +0
+00000192  4c 89 e9                                      @00a1   mov rcx, r13
+00000195  48 89 f2                                      @00a1   mov rdx, rsi
+00000198  41 ff d0                                      @00a1   call r8
+0000019b  48 ba 00 00 00 00 00 00 00 00                 @00b1   mov rdx, 0  # reloc Abs8 velo_region_exit +0
+000001a5  48 8b 4c 24 48                                @00b1   mov rcx, [rsp+0x48]
+000001aa  ff d2                                         @00b1   call rdx
+000001ac  48 b9 00 00 00 00 00 00 00 00                   -     mov rcx, 0  # reloc Abs8 velo_frame_pop +0
+000001b6  ff d1                                           -     call rcx
+000001b8  48 89 f0                                        -     mov rax, rsi
+000001bb  48 8b 5c 24 50                                  -     mov rbx, [rsp+0x50]
+000001c0  48 8b 74 24 58                                  -     mov rsi, [rsp+0x58]
+000001c5  48 8b 7c 24 60                                  -     mov rdi, [rsp+0x60]
+000001ca  4c 8b 64 24 68                                  -     mov r12, [rsp+0x68]
+000001cf  4c 8b 6c 24 70                                  -     mov r13, [rsp+0x70]
+000001d4  4c 8b 74 24 78                                  -     mov r14, [rsp+0x78]
+000001d9  4c 8b bc 24 80 00 00 00                         -     mov r15, [rsp+0x80]
+000001e1  48 81 c4 90 00 00 00                            -     add rsp, 0x90
+000001e8  48 89 ec                                        -     mov rsp, rbp
+000001eb  5d                                              -     pop rbp
+000001ec  c3                                              -     ret
+000001ed  49 b8 00 00 00 00 00 00 00 00                 @0070   mov r8, 0  # reloc Abs8 velo_words_get +0
+000001f7  48 89 f9                                      @0070   mov rcx, rdi
+000001fa  4c 89 fa                                      @0070   mov rdx, r15
+000001fd  41 ff d0                                      @0070   call r8
+00000200  49 b8 00 00 00 00 00 00 00 00                 @00ab   mov r8, 0  # reloc Abs8 velo_std_bit_not +0
+0000020a  48 89 c1                                      @00ab   mov rcx, rax
+0000020d  41 ff d0                                      @00ab   call r8
+00000210  48 89 c1                                      @00ab   mov rcx, rax
+00000213  48 85 c9                                        -     test rcx, rcx
+00000216  48 89 4c 24 30                                  -     mov [rsp+0x30], rcx
+0000021b  0f 85 14 00 00 00                               -     jne 0x235
+00000221  49 83 c7 01                                   @009c   add r15, 1
+00000225  0f 90 c0                                      @009c   seto al
+00000228  84 c0                                         @009c   test al, al
+0000022a  0f 85 e2 02 00 00                             @009c   jne 0x512
+00000230  e9 34 ff ff ff                                  -     jmp 0x169
+00000235  49 b8 00 00 00 00 00 00 00 00                 @00ac   mov r8, 0  # reloc Abs8 velo_std_ctz +0
+0000023f  48 8b 4c 24 30                                @00ac   mov rcx, [rsp+0x30]
+00000244  41 ff d0                                      @00ac   call r8
+00000247  48 89 44 24 38                                @00ac   mov [rsp+0x38], rax
+0000024c  4c 89 f8                                      @00ac   mov rax, r15
+0000024f  48 f7 2d da 02 00 00                          @0081   imul qword ptr [rip+0x2da]
+00000256  48 89 c1                                      @0081   mov rcx, rax
+00000259  41 0f 90 c1                                   @0081   seto r9b
+0000025d  45 84 c9                                      @0081   test r9b, r9b
+00000260  0f 85 ac 02 00 00                             @0081   jne 0x512
+00000266  b8 02 00 00 00                                  -     mov eax, 2
+0000026b  4c 8b 4c 24 38                                  -     mov r9, [rsp+0x38]
+00000270  49 f7 e9                                      @0083   imul r9
+00000273  41 0f 90 c3                                   @0083   seto r11b
+00000277  45 84 db                                      @0083   test r11b, r11b
+0000027a  0f 85 92 02 00 00                             @0083   jne 0x512
+00000280  48 03 c8                                      @0084   add rcx, rax
+00000283  0f 90 c0                                      @0084   seto al
+00000286  84 c0                                         @0084   test al, al
+00000288  0f 85 84 02 00 00                             @0084   jne 0x512
+0000028e  48 83 c1 01                                   @0086   add rcx, 1
+00000292  0f 90 c2                                      @0086   seto dl
+00000295  84 d2                                         @0086   test dl, dl
+00000297  0f 85 75 02 00 00                             @0086   jne 0x512
+0000029d  48 83 f9 01                                     -     cmp rcx, 1
+000002a1  41 0f 9f c2                                     -     setg r10b
+000002a5  4d 0f b6 ca                                   @008d   movzx r9, r10b
+000002a9  48 83 f9 01                                     -     cmp rcx, 1
+000002ad  0f 8e 0a 00 00 00                               -     jle 0x2bd
+000002b3  48 3b ce                                      @0094   cmp rcx, rsi
+000002b6  0f 9e c0                                      @0094   setle al
+000002b9  4c 0f b6 c8                                   @0094   movzx r9, al
+000002bd  4d 85 c9                                        -     test r9, r9
+000002c0  0f 85 08 00 00 00                               -     jne 0x2ce
+000002c6  4d 89 ee                                        -     mov r14, r13
+000002c9  e9 22 00 00 00                                  -     jmp 0x2f0
+000002ce  48 83 c3 01                                   @0096   add rbx, 1
+000002d2  41 0f 90 c2                                   @0096   seto r10b
+000002d6  45 84 d2                                      @0096   test r10b, r10b
+000002d9  0f 85 33 02 00 00                             @0096   jne 0x512
+000002df  4d 89 ee                                        -     mov r14, r13
+000002e2  4c 03 f1                                      @0097   add r14, rcx
+000002e5  0f 90 c0                                      @0097   seto al
+000002e8  84 c0                                         @0097   test al, al
+000002ea  0f 85 22 02 00 00                             @0097   jne 0x512
+000002f0  b9 01 00 00 00                                  -     mov ecx, 1
+000002f5  49 b8 00 00 00 00 00 00 00 00                 @00af   mov r8, 0  # reloc Abs8 velo_std_shl +0
+000002ff  48 8b 54 24 38                                @00af   mov rdx, [rsp+0x38]
+00000304  41 ff d0                                      @00af   call r8
+00000307  49 b8 00 00 00 00 00 00 00 00                 @00ad   mov r8, 0  # reloc Abs8 velo_std_bit_xor +0
+00000311  48 8b 4c 24 30                                @00ad   mov rcx, [rsp+0x30]
+00000316  48 89 c2                                      @00ad   mov rdx, rax
+00000319  41 ff d0                                      @00ad   call r8
+0000031c  48 89 c1                                      @00ad   mov rcx, rax
+0000031f  4d 89 f5                                      @00ad   mov r13, r14
+00000322  e9 ec fe ff ff                                  -     jmp 0x213
+00000327  4c 89 cf                                        -     mov rdi, r9
+0000032a  45 33 c0                                        -     xor r8d, r8d
+0000032d  45 84 c0                                      @0016   test r8b, r8b
+00000330  0f 85 c1 01 00 00                             @0016   jne 0x4f7
+00000336  45 33 db                                        -     xor r11d, r11d
+00000339  45 84 db                                      @0016   test r11b, r11b
+0000033c  0f 85 d0 01 00 00                             @0016   jne 0x512
+00000342  33 c9                                           -     xor ecx, ecx
+00000344  84 c9                                         @001b   test cl, cl
+00000346  0f 85 ab 01 00 00                             @001b   jne 0x4f7
+0000034c  45 33 c0                                        -     xor r8d, r8d
+0000034f  45 84 c0                                      @001b   test r8b, r8b
+00000352  0f 85 ba 01 00 00                             @001b   jne 0x512
+00000358  4c 89 f0                                        -     mov rax, r14
+0000035b  48 c1 e8 3f                                     -     shr rax, 0x3f
+0000035f  4d 8d 0c 06                                     -     lea r9, [r14+rax]
+00000363  4c 89 ca                                        -     mov rdx, r9
+00000366  48 d1 fa                                        -     sar rdx, 1
+00000369  49 c1 f9 06                                     -     sar r9, 6
+0000036d  49 c1 e9 3a                                     -     shr r9, 0x3a
+00000371  4e 8d 3c 0a                                     -     lea r15, [rdx+r9]
+00000375  48 89 d3                                        -     mov rbx, rdx
+00000378  4c 89 fa                                        -     mov rdx, r15
+0000037b  48 c1 fa 06                                     -     sar rdx, 6
+0000037f  48 b8 00 00 00 00 00 00 00 00                 @0021   mov rax, 0  # reloc Abs8 velo_words_get +0
+00000389  48 89 f9                                      @0021   mov rcx, rdi
+0000038c  ff d0                                         @0021   call rax
+0000038e  49 89 c4                                      @0021   mov r12, rax
+00000391  33 c9                                           -     xor ecx, ecx
+00000393  84 c9                                         @0025   test cl, cl
+00000395  0f 85 5c 01 00 00                             @0025   jne 0x4f7
+0000039b  33 c9                                           -     xor ecx, ecx
+0000039d  84 c9                                         @0025   test cl, cl
+0000039f  0f 85 6d 01 00 00                             @0025   jne 0x512
+000003a5  b9 01 00 00 00                                  -     mov ecx, 1
+000003aa  49 83 e7 c0                                     -     and r15, 0xffffffffffffffc0
+000003ae  48 89 da                                        -     mov rdx, rbx
+000003b1  49 2b d7                                        -     sub rdx, r15
+000003b4  49 b9 00 00 00 00 00 00 00 00                 @00a7   mov r9, 0  # reloc Abs8 velo_std_shl +0
+000003be  41 ff d1                                      @00a7   call r9
+000003c1  49 b9 00 00 00 00 00 00 00 00                 @00a5   mov r9, 0  # reloc Abs8 velo_std_bit_and +0
+000003cb  4c 89 e1                                      @00a5   mov rcx, r12
+000003ce  48 89 c2                                      @00a5   mov rdx, rax
+000003d1  41 ff d1                                      @00a5   call r9
+000003d4  48 85 c0                                        -     test rax, rax
+000003d7  0f 85 30 00 00 00                               -     jne 0x40d
+000003dd  33 c0                                           -     xor eax, eax
+000003df  84 c0                                         @002c   test al, al
+000003e1  0f 85 10 01 00 00                             @002c   jne 0x4f7
+000003e7  33 c9                                           -     xor ecx, ecx
+000003e9  84 c9                                         @002c   test cl, cl
+000003eb  0f 85 21 01 00 00                             @002c   jne 0x512
+000003f1  48 8b 44 24 40                                  -     mov rax, [rsp+0x40]
+000003f6  49 89 c1                                        -     mov r9, rax
+000003f9  49 c1 e9 3f                                     -     shr r9, 0x3f
+000003fd  4a 8d 1c 08                                     -     lea rbx, [rax+r9]
+00000401  48 d1 fb                                        -     sar rbx, 1
+00000404  49 3b dd                                        -     cmp rbx, r13
+00000407  0f 8c 17 00 00 00                               -     jl 0x424
+0000040d  49 83 c6 02                                   @004d   add r14, 2
+00000411  0f 90 c1                                      @004d   seto cl
+00000414  84 c9                                         @004d   test cl, cl
+00000416  0f 85 f6 00 00 00                             @004d   jne 0x512
+0000041c  49 89 f9                                        -     mov r9, rdi
+0000041f  e9 ef fc ff ff                                  -     jmp 0x113
+00000424  45 33 c9                                        -     xor r9d, r9d
+00000427  45 84 c9                                      @0035   test r9b, r9b
+0000042a  0f 85 c7 00 00 00                             @0035   jne 0x4f7
+00000430  33 c0                                           -     xor eax, eax
+00000432  84 c0                                         @0035   test al, al
+00000434  0f 85 d8 00 00 00                             @0035   jne 0x512
+0000043a  48 89 d9                                        -     mov rcx, rbx
+0000043d  48 c1 f9 05                                     -     sar rcx, 5
+00000441  48 c1 e9 3a                                     -     shr rcx, 0x3a
+00000445  4c 8d 3c 0b                                     -     lea r15, [rbx+rcx]
+00000449  4c 89 fa                                        -     mov rdx, r15
+0000044c  48 c1 fa 06                                     -     sar rdx, 6
+00000450  49 89 d4                                        -     mov r12, rdx
+00000453  49 b8 00 00 00 00 00 00 00 00                 @003c   mov r8, 0  # reloc Abs8 velo_words_get +0
+0000045d  48 89 f9                                      @003c   mov rcx, rdi
+00000460  41 ff d0                                      @003c   call r8
+00000463  48 89 44 24 30                                @003c   mov [rsp+0x30], rax
+00000468  33 d2                                           -     xor edx, edx
+0000046a  84 d2                                         @0040   test dl, dl
+0000046c  0f 85 85 00 00 00                             @0040   jne 0x4f7
+00000472  45 33 d2                                        -     xor r10d, r10d
+00000475  45 84 d2                                      @0040   test r10b, r10b
+00000478  0f 85 94 00 00 00                             @0040   jne 0x512
+0000047e  b9 01 00 00 00                                  -     mov ecx, 1
+00000483  49 83 e7 c0                                     -     and r15, 0xffffffffffffffc0
+00000487  48 89 da                                        -     mov rdx, rbx
+0000048a  49 2b d7                                        -     sub rdx, r15
+0000048d  48 b8 00 00 00 00 00 00 00 00                 @00aa   mov rax, 0  # reloc Abs8 velo_std_shl +0
+00000497  ff d0                                         @00aa   call rax
+00000499  49 b8 00 00 00 00 00 00 00 00                 @00a8   mov r8, 0  # reloc Abs8 velo_std_bit_or +0
+000004a3  48 8b 4c 24 30                                @00a8   mov rcx, [rsp+0x30]
+000004a8  48 89 c2                                      @00a8   mov rdx, rax
+000004ab  41 ff d0                                      @00a8   call r8
+000004ae  49 b9 00 00 00 00 00 00 00 00                 @0049   mov r9, 0  # reloc Abs8 velo_words_set +0
+000004b8  4c 89 e2                                      @0049   mov rdx, r12
+000004bb  49 89 c0                                      @0049   mov r8, rax
+000004be  48 89 f9                                      @0049   mov rcx, rdi
+000004c1  41 ff d1                                      @0049   call r9
+000004c4  49 03 de                                      @004b   add rbx, r14
+000004c7  0f 90 c1                                      @004b   seto cl
+000004ca  84 c9                                         @004b   test cl, cl
+000004cc  0f 85 40 00 00 00                             @004b   jne 0x512
+000004d2  e9 2d ff ff ff                                  -     jmp 0x404
+000004d7  48 8d 0d 00 00 00 00                          @000b   lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata3 -4
+000004de  ba 1d 00 00 00                                @000c   mov edx, 0x1d
+000004e3  49 b8 00 00 00 00 00 00 00 00                 @000d   mov r8, 0  # reloc Abs8 velo_panic +0
+000004ed  41 ff d0                                      @000d   call r8
+000004f0  0f 0b                                           -     ud2
+000004f2  e9 1b 00 00 00                                  -     jmp 0x512
+000004f7  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata4 -4
+000004fe  ba 18 00 00 00                                  -     mov edx, 0x18
+00000503  49 b9 00 00 00 00 00 00 00 00                   -     mov r9, 0  # reloc Abs8 velo_panic +0
+0000050d  41 ff d1                                        -     call r9
+00000510  0f 0b                                           -     ud2
+00000512  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata5 -4
+00000519  ba 10 00 00 00                                  -     mov edx, 0x10
+0000051e  49 bb 00 00 00 00 00 00 00 00                   -     mov r11, 0  # reloc Abs8 velo_panic +0
+00000528  41 ff d3                                        -     call r11
+0000052b  0f 0b                                           -     ud2
# +0000052d..+00000538  not decoded (data, padding or unreachable)

