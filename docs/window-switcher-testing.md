# 设置窗口跨屏与窗口切换回归检查

## Windows 实机

使用普通 Release 构建。记录 Windows 版本、各屏分辨率、方向、缩放、刷新率、渲染模式和窗口数量。切换时用有明显不同标题的窗口，避免仅凭同一应用的相同图标判断结果。

| 操作 | 预期 |
| --- | --- |
| 将设置窗口从 100% 主屏拖至 150% 副屏，再反向拖动 | 鼠标保持在标题栏的同一相对位置，松手和切页后不弹回 |
| 副屏依次放在左、右、上、下，包含不对齐的屏幕边缘 | 经过实际屏幕边界时换屏，负坐标有效 |
| 在副屏点下拉菜单、搜索、调整大小，再最大化和还原 | 点击位置和显示一致，菜单跟随设置窗口，最大化留出该屏顶栏和 Dock |
| 拖动最大化窗口跨屏，最小化再从 Dock 打开，断开副屏 | 还原时锚点稳定，断开后仍可从主位屏幕操作 |
| 在设置的窗口切换页开启接管，快速按 Alt+Tab 并连按往返 | 返回上一窗口，短按无面板闪烁，松键不遗留菜单 |
| 按住 Alt 持续按 Tab、Shift+Tab，跨页后取消 | 顺序稳定，选框跟随输入，Esc 返回原窗口 |
| 悬停卡片、移开、键盘导航、切换应用筛选，切换实时缩略图选项 | 侧预览不抢焦点，移动后旧预览消失，筛选时面板不跳动 |
| 搜索中文，候选期间松 Alt，选词后按 Enter | 不提前切换，最终激活目标窗口 |
| 在测试文档中请求关闭并取消保存提示 | 文档仍在时不从列表移除，焦点留给保存提示 |
| 在一组空白测试窗口中用关闭按钮和 Ctrl+W 快速关闭多张卡片 | 各卡独立消散，最多 6 组粒子，关闭请求不等待动画。同排图标卡片平滑补位，实时预览直接补位 |
| 动画中按 Esc、重新打开面板、切换筛选或输入搜索词 | 退出后没有残留粒子，新会话不继承旧动画，选框和点击区域一致 |
| 关闭面板动画或系统动画，重复关闭空白窗口 | 不显示粒子，窗口操作仍然有效 |
| 超过一页时翻页后按 Alt+1，再筛选后按 Alt+2 | 切到列表首项、筛选结果第二项，编号不会在新页重新开始 |
| 禁用接管，再测试全屏让行及 Ctrl+Alt+Tab | 由系统处理对应组合键 |

## 离屏检查

用临时配置目录，先退出正在使用的 DeskGlaze。在 Windows 的 PowerShell 中运行以下命令。自检使用单独的构建目录，避免覆盖正常程序。

```powershell
cargo build --release --features shot --target-dir target/shot
if ($LASTEXITCODE -ne 0) { throw "Build failed" }
$oldData = $env:APPDATA
$oldScreens = $env:DESKGLAZE_SCREENS
try {
    $env:APPDATA = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
    $env:DESKGLAZE_SCREENS = "1"
    Start-Process -FilePath ".\target\shot\release\deskglaze.exe" -ArgumentList "--shot","prefs-drag","switcher","switch-dust" -Wait
    Get-Content (Join-Path $env:APPDATA "DeskGlaze\log.txt") -Encoding UTF8
} finally {
    $env:APPDATA = $oldData
    $env:DESKGLAZE_SCREENS = $oldScreens
}
```

跨屏场景需要至少两块显示器。切换器场景需要至少两个可切换窗口，记录打开耗时和 120 次方向键处理与提交耗时。离屏检查不接管物理快捷键，不能测量显示器实际呈现时间或证明前台激活成功。日志中跳过的场景仍需实测。

`switch-dust` 在当前可见卡片上模拟最多 6 组粒子，不向应用发关闭消息。启用动画并关闭省电模式时，检查截图和日志，350 毫秒后动画应已停止。保存对话框与实际补位需在上表的实机场景检查。
