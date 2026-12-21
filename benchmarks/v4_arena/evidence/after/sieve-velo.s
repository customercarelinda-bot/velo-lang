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
  subq $0x80, %rsp
  movq %rbx, 0x40(%rsp)
  unwind SaveReg { clobber_offset: 0, reg: p3i }
  movq %rsi, 0x48(%rsp)
  unwind SaveReg { clobber_offset: 8, reg: p6i }
  movq %rdi, 0x50(%rsp)
  unwind SaveReg { clobber_offset: 16, reg: p7i }
  movq %r12, 0x58(%rsp)
  unwind SaveReg { clobber_offset: 24, reg: p12i }
  movq %r13, 0x60(%rsp)
  unwind SaveReg { clobber_offset: 32, reg: p13i }
  movq %r14, 0x68(%rsp)
  unwind SaveReg { clobber_offset: 40, reg: p14i }
  movq %r15, 0x70(%rsp)
  unwind SaveReg { clobber_offset: 48, reg: p15i }
block0:
  movq %rcx, %rsi
  load_ext_name userextname2+0, %r9
  movl (%r9), %r11d
  movl 4(%r9), %r10d
  load_ext_name userextname0+0, %rcx
  movl $0x5, %edx
  load_ext_name userextname1+0, %r8
  movl $0x1c, %r9d
  movl %r11d, 0x20(%rsp)
  movl %r10d, 0x28(%rsp)
  load_ext_name userextname3+0, %r11
  call    *%r11
  load_ext_name userextname4+0, %r11
  call    *%r11
  movq %rax, %r14
  movq %rsi, %r10
  addq $0x1, %r10
  seto %dil
  testb %dil, %dil
  jnz     label1; j label2
block2:
  movq %r10, %rax
  shrq $0x3f, %rax
  leaq (%r10, %rax), %r12
  sarq $1, %r12
  movq %r12, %rdi
  addq $0x3f, %rdi
  seto %cl
  testb %cl, %cl
  jnz     label3; j label4
block4:
  uninit  %rcx
  xorq %rcx, %rcx
  movq %rdi, %rdx
  sarq $0x5, %rdx
  shrq $0x3a, %rdx
  leaq (%rdi, %rdx), %rdx
  sarq $0x6, %rdx
  load_ext_name userextname5+0, %r8
  call    *%r8
  testq %rax, %rax
  jnz     label6; j label5
block6:
  movq 8(%rax), %rdi
  movq 0x10(%rax), %r15
  movq %rax, <offset:1>+8(%rsp)
  movl $0x3, %ebx
  jmp     label7
block7:
  movq %rbx, %rax
  imulq %rbx ;; implicit: %rax, %rdx
  seto %cl
  testb %cl, %cl
  jnz     label8; j label9
block9:
  cmpq %rsi, %rax
  movq %rax, %r13
  jle     label50; j label10
block10:
  jmp     label11
block11:
  cmpq $0x2, %rsi
  jnl     label13; j label12
block12:
  uninit  %rcx
  xorq %rcx, %rcx
  movq %rcx, %rbx
  movq %rcx, %r12
  jmp     label14
block13:
  movl $0x1, %ecx
  movq %rcx, %rbx
  movl $0x2, %ecx
  movq %rcx, %r12
  jmp     label14
block14:
  uninit  %r13
  xorq %r13, %r13
  jmp     label15
block15:
  cmpq %r15, %r13
  jl      label18; j label16
block16:
  jmp     label17
block17:
  uninit  %rsi
  xorq %rsi, %rsi
  load_ext_name userextname8+0, %r8
  movq %rbx, %rcx
  movq %rsi, %rdx
  call    *%r8
  load_ext_name userextname8+0, %r8
  movq %r12, %rcx
  movq %rsi, %rdx
  call    *%r8
  load_ext_name userextname9+0, %r8
  movq %r14, %rcx
  call    *%r8
  load_ext_name userextname10+0, %r8
  call    *%r8
  movq %rsi, %rax
  movq 0x40(%rsp), %rbx
  movq 0x48(%rsp), %rsi
  movq 0x50(%rsp), %rdi
  movq 0x58(%rsp), %r12
  movq 0x60(%rsp), %r13
  movq 0x68(%rsp), %r14
  movq 0x70(%rsp), %r15
  addq $0x80, %rsp
  movq %rbp, %rsp
  popq %rbp
  retq
block18:
  jmp     label19
block19:
  cmpq %r15, %r13
  jb      label21; j label20
block21:
  movq (%rdi, %r13, 8), %rax
  jmp     label22
block22:
  notq %rax
  jmp     label23
block23:
  testq %rax, %rax
  movq %rax, %r8
  jnz     label29; j label24
block24:
  jmp     label25
block25:
  jmp     label26
block26:
  addq $0x1, %r13
  seto %r11b
  testb %r11b, %r11b
  jnz     label27; j label28
block28:
  jmp     label15
block29:
  movq %r13, %rax
  imulq (%rip) ;; implicit: %rax, %rdx
  movq %rax, %r9
  seto %cl
  testb %cl, %cl
  jnz     label30; j label31
block31:
  movl $0x2, %eax
  movq %r8, %r10
  tzcntq %r10, %r11
  imulq %r11 ;; implicit: %rax, %rdx
  seto %r8b
  testb %r8b, %r8b
  jnz     label32; j label33
block33:
  addq %rax, %r9
  seto %al
  testb %al, %al
  jnz     label34; j label35
block35:
  addq $0x1, %r9
  seto %al
  testb %al, %al
  jnz     label36; j label37
block37:
  cmpq $0x1, %r9
  setg %dl
  movzbq %dl, %rcx
  cmpq $0x1, %r9
  jnle    label39; j label38
block38:
  jmp     label40
block39:
  cmpq %rsi, %r9
  setle %al
  movzbq %al, %rcx
  jmp     label40
block40:
  testq %rcx, %rcx
  jnz     label42; j label41
block41:
  movq %rbx, %rcx
  movq %r12, %r8
  jmp     label47
block42:
  movq %rbx, %rcx
  addq $0x1, %rcx
  seto %dl
  testb %dl, %dl
  jnz     label43; j label44
block44:
  movq %r12, %r8
  addq %r9, %r8
  seto %al
  testb %al, %al
  jnz     label45; j label46
block46:
  jmp     label47
block47:
  cmpq $0x40, %r11
  jnb     label49; j label48
block48:
  movl $0x1, %edx
  shlxq %r11, %rdx, %rdx
  xorq %rdx, %r10
  movq %r10, %rax
  movq %rcx, %rbx
  movq %r8, %r12
  jmp     label23
block50:
  jmp     label51
block51:
  movq %rbx, %rdx
  shrq $0x7, %rdx
  cmpq %r15, %rdx
  jb      label53; j label52
block53:
  movq (%rdi, %rdx, 8), %rax
  jmp     label54
block54:
  movq %rbx, %rcx
  shrq $1, %rcx
  andq $0x3f, %rcx
  btq %rcx, %rax
  jnb     label56; j label55
block55:
  jmp     label60
block56:
  shrq $1, %r13
  jmp     label57
block57:
  cmpq %r12, %r13
  jl      label63; j label58
block58:
  jmp     label59
block59:
  jmp     label60
block60:
  addq $0x2, %rbx
  seto %al
  testb %al, %al
  jnz     label61; j label62
block62:
  jmp     label7
block63:
  jmp     label64
block64:
  movq %r13, %rdx
  shrq $0x6, %rdx
  cmpq %r15, %rdx
  movq %rdx, <offset:1>+(%rsp)
  jb      label66; j label65
block66:
  movq <offset:1>+(%rsp), %rdx
  movq (%rdi, %rdx, 8), %r8
  jmp     label67
block67:
  jmp     label68
block68:
  cmpq %r15, %rdx
  jb      label70; j label69
block70:
  movq %r13, %r9
  andq $0x3f, %r9
  movl $0x1, %r10d
  shlxq %r9, %r10, %r9
  orq %r9, %r8
  movq %r8, (%rdi, %rdx, 8)
  uninit  %r10
  xorq %r10, %r10
  jmp     label71
block71:
  addq %rbx, %r13
  seto %r11b
  testb %r11b, %r11b
  jnz     label72; j label73
block73:
  jmp     label57
block1:
  jmp     label74
block3:
  jmp     label74
block5:
  load_ext_name userextname11+0, %rcx
  movl $0x1d, %edx
  load_ext_name userextname12+0, %r10
  call    *%r10
  ud2
block8:
  jmp     label74
block20:
  load_ext_name userextname6+0, %rax
  movq <offset:1>+8(%rsp), %rcx
  movq %r13, %rdx
  call    *%rax
  jmp     label22
block27:
  jmp     label74
block30:
  jmp     label74
block32:
  jmp     label74
block34:
  jmp     label74
block36:
  jmp     label74
block43:
  jmp     label74
block45:
  jmp     label74
block49:
  load_ext_name userextname14+0, %rcx
  movl $0x1c, %edx
  load_ext_name userextname12+0, %r8
  call    *%r8
  ud2
block52:
  load_ext_name userextname6+0, %rax
  movq <offset:1>+8(%rsp), %rcx
  call    *%rax
  jmp     label54
block61:
  jmp     label74
block65:
  load_ext_name userextname6+0, %r11
  movq <offset:1>+8(%rsp), %rcx
  movq <offset:1>+(%rsp), %rdx
  call    *%r11
  movq <offset:1>+(%rsp), %rdx
  movq %rax, %r8
  jmp     label67
block69:
  movq %r13, %r9
  andq $0x3f, %r9
  movl $0x1, %r10d
  shlxq %r9, %r10, %r9
  orq %r9, %r8
  load_ext_name userextname7+0, %r9
  movq <offset:1>+8(%rsp), %rcx
  call    *%r9
  movslq %eax, %r10
  jmp     label71
block72:
  jmp     label74
block74:
  load_ext_name userextname13+0, %rcx
  movl $0x10, %edx
  load_ext_name userextname12+0, %rax
  call    *%rax
  ud2

# 1080 bytes before relocation, function-relative offsets
# @00b0  +006f..+0082 49 bb 00 00 00 00 00 00 00 00 41 ff d3 49 89 c6 49 89 f2
# @0002  +0082..+0093 49 83 c2 01 40 0f 90 c7 40 84 ff 0f 85 82 03 00 00
# @0007  +00a4..+00b3 48 83 c7 3f 0f 90 c1 84 c9 0f 85 62 03 00 00
# @000a  +00c8..+00d5 49 b8 00 00 00 00 00 00 00 00 41 ff d0
# @000e  +00eb..+00f0 bb 03 00 00 00
# @0013  +00f3..+0101 48 f7 eb 0f 90 c1 84 c9 0f 85 14 03 00 00
# @009e  +0144..+0157 49 b8 00 00 00 00 00 00 00 00 48 89 d9 48 89 f2 41 ff d0
# @00a1  +0157..+016a 49 b8 00 00 00 00 00 00 00 00 4c 89 e1 48 89 f2 41 ff d0
# @00b1  +016a..+017a 49 b8 00 00 00 00 00 00 00 00 4c 89 f1 41 ff d0
# @0070  +01b9..+01c2 4d 3b ef 0f 83 b6 01 00 00
# @0070  +01c2..+01c6 4a 8b 04 ef
# @00ab  +01c6..+01c9 48 f7 d0
# @009c  +01d5..+01e6 49 83 c5 01 41 0f 90 c3 45 84 db 0f 85 2f 02 00 00
# @0081  +01ee..+0203 48 f7 2d 3b 02 00 00 49 89 c1 0f 90 c1 84 c9 0f 85 12 02 00 00
# @00ac  +020b..+0210 f3 4d 0f bc da
# @0083  +0210..+0220 49 f7 eb 41 0f 90 c0 45 84 c0 0f 85 f5 01 00 00
# @0084  +0220..+022e 4c 03 c8 0f 90 c0 84 c0 0f 85 e7 01 00 00
# @0086  +022e..+023d 49 83 c1 01 0f 90 c0 84 c0 0f 85 d8 01 00 00
# @008d  +0244..+0248 48 0f b6 ca
# @0094  +0252..+025c 4c 3b ce 0f 9e c0 48 0f b6 c8
# @0096  +0273..+0282 48 83 c1 01 0f 90 c2 84 d2 0f 85 93 01 00 00
# @0097  +0285..+0293 4d 03 c1 0f 90 c0 84 c0 0f 85 82 01 00 00
# @00af  +0293..+029d 49 83 fb 40 0f 83 f4 00 00 00
# @00ad  +02a7..+02b3 4c 33 d2 4c 89 d0 48 89 cb 4d 89 c4
# @0021  +02bf..+02c8 49 3b d7 0f 83 e4 00 00 00
# @0021  +02c8..+02cc 48 8b 04 d7
# @004d  +02ec..+02fb 48 83 c3 02 0f 90 c0 84 c0 0f 85 1a 01 00 00
# @003c  +0307..+0315 49 3b d7 48 89 54 24 30 0f 83 ad 00 00 00
# @003c  +031a..+031e 4c 8b 04 d7
# @0049  +031e..+0327 49 3b d7 0f 83 bf 00 00 00
# @0049  +033c..+0340 4c 89 04 d7
# @004b  +0343..+0353 4c 03 eb 41 0f 90 c3 45 84 db 0f 85 c2 00 00 00
# @000b  +0358..+035f 48 8d 0d 00 00 00 00
# @000c  +035f..+0364 ba 1d 00 00 00
# @000d  +0364..+0371 49 ba 00 00 00 00 00 00 00 00 41 ff d2
# @0070  +0378..+0391 48 b8 00 00 00 00 00 00 00 00 48 8b 4c 24 38 4c 89 ea ff d0 e9 35 fe ff ff
# @0021  +03ac..+03c2 48 b8 00 00 00 00 00 00 00 00 48 8b 4c 24 38 ff d0 e9 0a ff ff ff
# @003c  +03c2..+03e6 49 bb 00 00 00 00 00 00 00 00 48 8b 4c 24 38 48 8b 54 24 30 41 ff d3 48 8b 54 24 30 49 89 c0 e9 38 ff ff ff
# @00a8  +03f8..+03fb 4d 0b c1
# @0049  +03fb..+0415 49 b9 00 00 00 00 00 00 00 00 48 8b 4c 24 38 41 ff d1 4c 63 d0 e9 2e ff ff ff
# x86-64 disassembly (Intel, before relocation)
# offset   bytes                                         SSA     instruction
+00000000  55                                              -     push rbp
+00000001  48 89 e5                                        -     mov rbp, rsp
+00000004  48 81 ec 80 00 00 00                            -     sub rsp, 0x80
+0000000b  48 89 5c 24 40                                  -     mov [rsp+0x40], rbx
+00000010  48 89 74 24 48                                  -     mov [rsp+0x48], rsi
+00000015  48 89 7c 24 50                                  -     mov [rsp+0x50], rdi
+0000001a  4c 89 64 24 58                                  -     mov [rsp+0x58], r12
+0000001f  4c 89 6c 24 60                                  -     mov [rsp+0x60], r13
+00000024  4c 89 74 24 68                                  -     mov [rsp+0x68], r14
+00000029  4c 89 7c 24 70                                  -     mov [rsp+0x70], r15
+0000002e  48 89 ce                                        -     mov rsi, rcx
+00000031  4c 8d 0d 00 00 00 00                            -     lea r9, [rip]  # reloc X86CallPCRel4 velo_fn_5a172caa58af1ab87b4e18ce7ff44a4b16458108d697b84a72ff1f23b98bf5de_location -4
+00000038  45 8b 19                                        -     mov r11d, [r9]
+0000003b  45 8b 51 04                                     -     mov r10d, [r9+4]
+0000003f  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata1 -4
+00000046  ba 05 00 00 00                                  -     mov edx, 5
+0000004b  4c 8d 05 00 00 00 00                            -     lea r8, [rip]  # reloc X86CallPCRel4 .Ldata2 -4
+00000052  41 b9 1c 00 00 00                               -     mov r9d, 0x1c
+00000058  44 89 5c 24 20                                  -     mov [rsp+0x20], r11d
+0000005d  44 89 54 24 28                                  -     mov [rsp+0x28], r10d
+00000062  49 bb 00 00 00 00 00 00 00 00                   -     mov r11, 0  # reloc Abs8 velo_frame_push +0
+0000006c  41 ff d3                                        -     call r11
+0000006f  49 bb 00 00 00 00 00 00 00 00                 @00b0   mov r11, 0  # reloc Abs8 velo_region_enter +0
+00000079  41 ff d3                                      @00b0   call r11
+0000007c  49 89 c6                                      @00b0   mov r14, rax
+0000007f  49 89 f2                                      @00b0   mov r10, rsi
+00000082  49 83 c2 01                                   @0002   add r10, 1
+00000086  40 0f 90 c7                                   @0002   seto dil
+0000008a  40 84 ff                                      @0002   test dil, dil
+0000008d  0f 85 82 03 00 00                             @0002   jne 0x415
+00000093  4c 89 d0                                        -     mov rax, r10
+00000096  48 c1 e8 3f                                     -     shr rax, 0x3f
+0000009a  4d 8d 24 02                                     -     lea r12, [r10+rax]
+0000009e  49 d1 fc                                        -     sar r12, 1
+000000a1  4c 89 e7                                        -     mov rdi, r12
+000000a4  48 83 c7 3f                                   @0007   add rdi, 0x3f
+000000a8  0f 90 c1                                      @0007   seto cl
+000000ab  84 c9                                         @0007   test cl, cl
+000000ad  0f 85 62 03 00 00                             @0007   jne 0x415
+000000b3  48 33 c9                                        -     xor rcx, rcx
+000000b6  48 89 fa                                        -     mov rdx, rdi
+000000b9  48 c1 fa 05                                     -     sar rdx, 5
+000000bd  48 c1 ea 3a                                     -     shr rdx, 0x3a
+000000c1  48 03 d7                                        -     add rdx, rdi
+000000c4  48 c1 fa 06                                     -     sar rdx, 6
+000000c8  49 b8 00 00 00 00 00 00 00 00                 @000a   mov r8, 0  # reloc Abs8 velo_region_words_filled +0
+000000d2  41 ff d0                                      @000a   call r8
+000000d5  48 85 c0                                        -     test rax, rax
+000000d8  0f 84 7a 02 00 00                               -     je 0x358
+000000de  48 8b 78 08                                     -     mov rdi, [rax+8]
+000000e2  4c 8b 78 10                                     -     mov r15, [rax+0x10]
+000000e6  48 89 44 24 38                                  -     mov [rsp+0x38], rax
+000000eb  bb 03 00 00 00                                @000e   mov ebx, 3
+000000f0  48 89 d8                                        -     mov rax, rbx
+000000f3  48 f7 eb                                      @0013   imul rbx
+000000f6  0f 90 c1                                      @0013   seto cl
+000000f9  84 c9                                         @0013   test cl, cl
+000000fb  0f 85 14 03 00 00                             @0013   jne 0x415
+00000101  48 3b c6                                        -     cmp rax, rsi
+00000104  49 89 c5                                        -     mov r13, rax
+00000107  0f 8e ab 01 00 00                               -     jle 0x2b8
+0000010d  48 83 fe 02                                     -     cmp rsi, 2
+00000111  0f 8d 0e 00 00 00                               -     jge 0x125
+00000117  48 33 c9                                        -     xor rcx, rcx
+0000011a  48 89 cb                                        -     mov rbx, rcx
+0000011d  49 89 cc                                        -     mov r12, rcx
+00000120  e9 10 00 00 00                                  -     jmp 0x135
+00000125  b9 01 00 00 00                                  -     mov ecx, 1
+0000012a  48 89 cb                                        -     mov rbx, rcx
+0000012d  b9 02 00 00 00                                  -     mov ecx, 2
+00000132  49 89 cc                                        -     mov r12, rcx
+00000135  4d 33 ed                                        -     xor r13, r13
+00000138  4d 3b ef                                        -     cmp r13, r15
+0000013b  0f 8c 78 00 00 00                               -     jl 0x1b9
+00000141  48 33 f6                                        -     xor rsi, rsi
+00000144  49 b8 00 00 00 00 00 00 00 00                 @009e   mov r8, 0  # reloc Abs8 velo_print_word +0
+0000014e  48 89 d9                                      @009e   mov rcx, rbx
+00000151  48 89 f2                                      @009e   mov rdx, rsi
+00000154  41 ff d0                                      @009e   call r8
+00000157  49 b8 00 00 00 00 00 00 00 00                 @00a1   mov r8, 0  # reloc Abs8 velo_print_word +0
+00000161  4c 89 e1                                      @00a1   mov rcx, r12
+00000164  48 89 f2                                      @00a1   mov rdx, rsi
+00000167  41 ff d0                                      @00a1   call r8
+0000016a  49 b8 00 00 00 00 00 00 00 00                 @00b1   mov r8, 0  # reloc Abs8 velo_region_exit +0
+00000174  4c 89 f1                                      @00b1   mov rcx, r14
+00000177  41 ff d0                                      @00b1   call r8
+0000017a  49 b8 00 00 00 00 00 00 00 00                   -     mov r8, 0  # reloc Abs8 velo_frame_pop +0
+00000184  41 ff d0                                        -     call r8
+00000187  48 89 f0                                        -     mov rax, rsi
+0000018a  48 8b 5c 24 40                                  -     mov rbx, [rsp+0x40]
+0000018f  48 8b 74 24 48                                  -     mov rsi, [rsp+0x48]
+00000194  48 8b 7c 24 50                                  -     mov rdi, [rsp+0x50]
+00000199  4c 8b 64 24 58                                  -     mov r12, [rsp+0x58]
+0000019e  4c 8b 6c 24 60                                  -     mov r13, [rsp+0x60]
+000001a3  4c 8b 74 24 68                                  -     mov r14, [rsp+0x68]
+000001a8  4c 8b 7c 24 70                                  -     mov r15, [rsp+0x70]
+000001ad  48 81 c4 80 00 00 00                            -     add rsp, 0x80
+000001b4  48 89 ec                                        -     mov rsp, rbp
+000001b7  5d                                              -     pop rbp
+000001b8  c3                                              -     ret
+000001b9  4d 3b ef                                      @0070   cmp r13, r15
+000001bc  0f 83 b6 01 00 00                             @0070   jae 0x378
+000001c2  4a 8b 04 ef                                   @0070   mov rax, [rdi+r13*8]
+000001c6  48 f7 d0                                      @00ab   not rax
+000001c9  48 85 c0                                        -     test rax, rax
+000001cc  49 89 c0                                        -     mov r8, rax
+000001cf  0f 85 16 00 00 00                               -     jne 0x1eb
+000001d5  49 83 c5 01                                   @009c   add r13, 1
+000001d9  41 0f 90 c3                                   @009c   seto r11b
+000001dd  45 84 db                                      @009c   test r11b, r11b
+000001e0  0f 85 2f 02 00 00                             @009c   jne 0x415
+000001e6  e9 4d ff ff ff                                  -     jmp 0x138
+000001eb  4c 89 e8                                        -     mov rax, r13
+000001ee  48 f7 2d 3b 02 00 00                          @0081   imul qword ptr [rip+0x23b]
+000001f5  49 89 c1                                      @0081   mov r9, rax
+000001f8  0f 90 c1                                      @0081   seto cl
+000001fb  84 c9                                         @0081   test cl, cl
+000001fd  0f 85 12 02 00 00                             @0081   jne 0x415
+00000203  b8 02 00 00 00                                  -     mov eax, 2
+00000208  4d 89 c2                                        -     mov r10, r8
+0000020b  f3 4d 0f bc da                                @00ac   tzcnt r11, r10
+00000210  49 f7 eb                                      @0083   imul r11
+00000213  41 0f 90 c0                                   @0083   seto r8b
+00000217  45 84 c0                                      @0083   test r8b, r8b
+0000021a  0f 85 f5 01 00 00                             @0083   jne 0x415
+00000220  4c 03 c8                                      @0084   add r9, rax
+00000223  0f 90 c0                                      @0084   seto al
+00000226  84 c0                                         @0084   test al, al
+00000228  0f 85 e7 01 00 00                             @0084   jne 0x415
+0000022e  49 83 c1 01                                   @0086   add r9, 1
+00000232  0f 90 c0                                      @0086   seto al
+00000235  84 c0                                         @0086   test al, al
+00000237  0f 85 d8 01 00 00                             @0086   jne 0x415
+0000023d  49 83 f9 01                                     -     cmp r9, 1
+00000241  0f 9f c2                                        -     setg dl
+00000244  48 0f b6 ca                                   @008d   movzx rcx, dl
+00000248  49 83 f9 01                                     -     cmp r9, 1
+0000024c  0f 8e 0a 00 00 00                               -     jle 0x25c
+00000252  4c 3b ce                                      @0094   cmp r9, rsi
+00000255  0f 9e c0                                      @0094   setle al
+00000258  48 0f b6 c8                                   @0094   movzx rcx, al
+0000025c  48 85 c9                                        -     test rcx, rcx
+0000025f  0f 85 0b 00 00 00                               -     jne 0x270
+00000265  48 89 d9                                        -     mov rcx, rbx
+00000268  4d 89 e0                                        -     mov r8, r12
+0000026b  e9 23 00 00 00                                  -     jmp 0x293
+00000270  48 89 d9                                        -     mov rcx, rbx
+00000273  48 83 c1 01                                   @0096   add rcx, 1
+00000277  0f 90 c2                                      @0096   seto dl
+0000027a  84 d2                                         @0096   test dl, dl
+0000027c  0f 85 93 01 00 00                             @0096   jne 0x415
+00000282  4d 89 e0                                        -     mov r8, r12
+00000285  4d 03 c1                                      @0097   add r8, r9
+00000288  0f 90 c0                                      @0097   seto al
+0000028b  84 c0                                         @0097   test al, al
+0000028d  0f 85 82 01 00 00                             @0097   jne 0x415
+00000293  49 83 fb 40                                   @00af   cmp r11, 0x40
+00000297  0f 83 f4 00 00 00                             @00af   jae 0x391
+0000029d  ba 01 00 00 00                                  -     mov edx, 1
+000002a2  c4 e2 a1 f7 d2                                  -     shlx rdx, rdx, r11
+000002a7  4c 33 d2                                      @00ad   xor r10, rdx
+000002aa  4c 89 d0                                      @00ad   mov rax, r10
+000002ad  48 89 cb                                      @00ad   mov rbx, rcx
+000002b0  4d 89 c4                                      @00ad   mov r12, r8
+000002b3  e9 11 ff ff ff                                  -     jmp 0x1c9
+000002b8  48 89 da                                        -     mov rdx, rbx
+000002bb  48 c1 ea 07                                     -     shr rdx, 7
+000002bf  49 3b d7                                      @0021   cmp rdx, r15
+000002c2  0f 83 e4 00 00 00                             @0021   jae 0x3ac
+000002c8  48 8b 04 d7                                   @0021   mov rax, [rdi+rdx*8]
+000002cc  48 89 d9                                        -     mov rcx, rbx
+000002cf  48 d1 e9                                        -     shr rcx, 1
+000002d2  48 83 e1 3f                                     -     and rcx, 0x3f
+000002d6  48 0f a3 c8                                     -     bt rax, rcx
+000002da  0f 82 0c 00 00 00                               -     jb 0x2ec
+000002e0  49 d1 ed                                        -     shr r13, 1
+000002e3  4d 3b ec                                        -     cmp r13, r12
+000002e6  0f 8c 14 00 00 00                               -     jl 0x300
+000002ec  48 83 c3 02                                   @004d   add rbx, 2
+000002f0  0f 90 c0                                      @004d   seto al
+000002f3  84 c0                                         @004d   test al, al
+000002f5  0f 85 1a 01 00 00                             @004d   jne 0x415
+000002fb  e9 f0 fd ff ff                                  -     jmp 0xf0
+00000300  4c 89 ea                                        -     mov rdx, r13
+00000303  48 c1 ea 06                                     -     shr rdx, 6
+00000307  49 3b d7                                      @003c   cmp rdx, r15
+0000030a  48 89 54 24 30                                @003c   mov [rsp+0x30], rdx
+0000030f  0f 83 ad 00 00 00                             @003c   jae 0x3c2
+00000315  48 8b 54 24 30                                  -     mov rdx, [rsp+0x30]
+0000031a  4c 8b 04 d7                                   @003c   mov r8, [rdi+rdx*8]
+0000031e  49 3b d7                                      @0049   cmp rdx, r15
+00000321  0f 83 bf 00 00 00                             @0049   jae 0x3e6
+00000327  4d 89 e9                                        -     mov r9, r13
+0000032a  49 83 e1 3f                                     -     and r9, 0x3f
+0000032e  41 ba 01 00 00 00                               -     mov r10d, 1
+00000334  c4 42 b1 f7 ca                                  -     shlx r9, r10, r9
+00000339  4d 0b c1                                        -     or r8, r9
+0000033c  4c 89 04 d7                                   @0049   mov [rdi+rdx*8], r8
+00000340  4d 33 d2                                        -     xor r10, r10
+00000343  4c 03 eb                                      @004b   add r13, rbx
+00000346  41 0f 90 c3                                   @004b   seto r11b
+0000034a  45 84 db                                      @004b   test r11b, r11b
+0000034d  0f 85 c2 00 00 00                             @004b   jne 0x415
+00000353  e9 8b ff ff ff                                  -     jmp 0x2e3
+00000358  48 8d 0d 00 00 00 00                          @000b   lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata3 -4
+0000035f  ba 1d 00 00 00                                @000c   mov edx, 0x1d
+00000364  49 ba 00 00 00 00 00 00 00 00                 @000d   mov r10, 0  # reloc Abs8 velo_panic +0
+0000036e  41 ff d2                                      @000d   call r10
+00000371  0f 0b                                           -     ud2
+00000373  e9 9d 00 00 00                                  -     jmp 0x415
+00000378  48 b8 00 00 00 00 00 00 00 00                 @0070   mov rax, 0  # reloc Abs8 velo_words_get +0
+00000382  48 8b 4c 24 38                                @0070   mov rcx, [rsp+0x38]
+00000387  4c 89 ea                                      @0070   mov rdx, r13
+0000038a  ff d0                                         @0070   call rax
+0000038c  e9 35 fe ff ff                                @0070   jmp 0x1c6
+00000391  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata5 -4
+00000398  ba 1c 00 00 00                                  -     mov edx, 0x1c
+0000039d  49 b8 00 00 00 00 00 00 00 00                   -     mov r8, 0  # reloc Abs8 velo_panic +0
+000003a7  41 ff d0                                        -     call r8
+000003aa  0f 0b                                           -     ud2
+000003ac  48 b8 00 00 00 00 00 00 00 00                 @0021   mov rax, 0  # reloc Abs8 velo_words_get +0
+000003b6  48 8b 4c 24 38                                @0021   mov rcx, [rsp+0x38]
+000003bb  ff d0                                         @0021   call rax
+000003bd  e9 0a ff ff ff                                @0021   jmp 0x2cc
+000003c2  49 bb 00 00 00 00 00 00 00 00                 @003c   mov r11, 0  # reloc Abs8 velo_words_get +0
+000003cc  48 8b 4c 24 38                                @003c   mov rcx, [rsp+0x38]
+000003d1  48 8b 54 24 30                                @003c   mov rdx, [rsp+0x30]
+000003d6  41 ff d3                                      @003c   call r11
+000003d9  48 8b 54 24 30                                @003c   mov rdx, [rsp+0x30]
+000003de  49 89 c0                                      @003c   mov r8, rax
+000003e1  e9 38 ff ff ff                                @003c   jmp 0x31e
+000003e6  4d 89 e9                                        -     mov r9, r13
+000003e9  49 83 e1 3f                                     -     and r9, 0x3f
+000003ed  41 ba 01 00 00 00                               -     mov r10d, 1
+000003f3  c4 42 b1 f7 ca                                  -     shlx r9, r10, r9
+000003f8  4d 0b c1                                      @00a8   or r8, r9
+000003fb  49 b9 00 00 00 00 00 00 00 00                 @0049   mov r9, 0  # reloc Abs8 velo_words_set +0
+00000405  48 8b 4c 24 38                                @0049   mov rcx, [rsp+0x38]
+0000040a  41 ff d1                                      @0049   call r9
+0000040d  4c 63 d0                                      @0049   movsxd r10, eax
+00000410  e9 2e ff ff ff                                @0049   jmp 0x343
+00000415  48 8d 0d 00 00 00 00                            -     lea rcx, [rip]  # reloc X86CallPCRel4 .Ldata4 -4
+0000041c  ba 10 00 00 00                                  -     mov edx, 0x10
+00000421  48 b8 00 00 00 00 00 00 00 00                   -     mov rax, 0  # reloc Abs8 velo_panic +0
+0000042b  ff d0                                           -     call rax
+0000042d  0f 0b                                           -     ud2
# +0000042f..+00000438  not decoded (data, padding or unreachable)

