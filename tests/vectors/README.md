# 协议测试向量

存放来自公开规范附录的测试向量（仅向量数据，不包含第三方 GPL/AGPL 代码）：
- `rfb_handshake/`：RFB 003.889 握手与安全类型协商
- `srp6a/`：SRP-6a（4096/g=5/SHA-512/PBKDF2）验证向量
- `record_layer/`：AES-128-CBC + SHA-1(seq || plaintext) 记录层向量
- `srtp/`：SRTP AES-256-CM + HMAC-SHA1-80 解密向量
- `display_config/`：`0x1d` SetDisplayConfiguration 向量
