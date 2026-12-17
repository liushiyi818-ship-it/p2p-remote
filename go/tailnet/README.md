# go/tailnet（M4：异地组网）

M4 阶段封装 `tsnet.Server`，向 `crates/pr-net` 提供 TCP Dial 与保留报文边界的 UDP ListenPacket。
