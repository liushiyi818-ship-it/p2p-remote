# 协议实现笔记

> 记录 M0–M4 调试过程中核实的协议细节、边界情况与测试向量来源。

## 合规要求
- 仅引入 MIT / Apache-2.0 / BSD 许可依赖。
- 参考 AGPL/GPL 项目（如 iShareScreen、pippin、macvnc、OpenScreens）时**只读文档与公开测试向量，不抄代码**。
- 可借鉴 MIT 项目（zDesk、rootshellVNC），需保留版权声明。

## Apple 屏幕共享高性能模式（RFB 003.889，非当前范围）

> 当前产品仅做 Windows 被控端与 Android 控制端之间的远程连接，以下 Apple 协议记录保留作内核参考，不在当前实施范围。
- 版本握手：`RFB 003.889\n`
- 安全类型：type 33（RSA1 信封 + SRP-6a：4096-bit / g=5 / SHA-512 / PBKDF2）
- 包装密钥：`SHA256(K)[0:16]`
- 记录层：AES-128-CBC 持续上下文 + `SHA-1(seq || plaintext)` 完整性校验 + `0x44f` 重新密钥
- 虚拟显示器：`0x1d` SetDisplayConfiguration、`0x09` AutoFBU
- 媒体流：`0x1c` MediaStreamOptions（M0 先只报 H.264 payload 123，`tilesPerFrame=1`，兼容 Android / AMD）
