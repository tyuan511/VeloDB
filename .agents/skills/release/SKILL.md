---
name: release
description: VeloDB 标准发版流程：根据上一个 tag 以来的提交生成 docs/release-note/vX.Y.Z.md，同步更新 Cargo.toml / Cargo.lock / macos/Info.plist 版本号，执行 locked 测试与检查，提交并推送 tag 触发 GitHub Actions 发布带 Release Note 的安装包。当用户说“发版”、“发个版本”、“release”、“打 tag 发布”时使用。
---

# VeloDB 发版流程规范

执行发版时严格按以下步骤顺序进行：

## 1. 确认目标版本号与变更范围
1. 检查当前工作区是否干净（`git status -s`）。
2. 查找上一个发布标签并查看提交记录：
   ```bash
   git describe --tags --abbrev=0
   git log <prev_tag>..HEAD --oneline
   ```
3. 与用户确认或按语义化版本确定本次目标版本 `X.Y.Z`（Tag 为 `vX.Y.Z`）。

## 2. 生成 Release Note
在 `docs/release-note/vX.Y.Z.md` 创建本版本的发行说明（中文为主，结构清晰）：
- 标题：`# VeloDB vX.Y.Z` + 发布日期
- 建议分组：
  - `## ✨ 新功能`
  - `## 🎨 界面与交互优化`
  - `## 🐛 问题修复`
  - `## 🔐 安全与稳定性`（如涉及凭据、权限、并发保护）
- 只写有实际代码/提交支撑的内容，不编造未验证的项。

## 3. 同步版本号
同步修改以下 3 个文件中的版本号为 `X.Y.Z`：
1. `Cargo.toml`（`[package] version = "X.Y.Z"`）
2. `Cargo.lock`（`name = "velodb"` 对应的 `version = "X.Y.Z"`）
3. `macos/Info.plist`（`CFBundleShortVersionString` 与 `CFBundleVersion`）

## 4. 发版前本地校验
必须确保锁定依赖下零警告通过测试与二进制检查：
```bash
cargo test --locked && cargo check --bins --locked
```

## 5. 提交、打 Tag 并推送
```bash
git add Cargo.toml Cargo.lock macos/Info.plist docs/release-note/vX.Y.Z.md
git commit -m "release: publish VeloDB vX.Y.Z"
git tag -a vX.Y.Z -m "Release VeloDB vX.Y.Z"
git push origin main vX.Y.Z
```

## 6. CI 自动发布说明
推送 `vX.Y.Z` 标签后，`.github/workflows/release.yml` 会自动：
- 校验 Tag 与 `Cargo.toml` 版本一致；
- 构建 macOS arm64 / macOS x86_64 / Windows x86_64 / Linux x86_64 安装包；
- 读取 `docs/release-note/vX.Y.Z.md` 作为 GitHub Release 正文（若不存在则回退为 `--generate-notes`）。
