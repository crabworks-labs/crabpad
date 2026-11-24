# 构建、打包与窗口探针共用的工作区/产物路径。相对覆盖值始终相对仓库根。
function Resolve-BuildPaths {
    param([string]$RepositoryRoot, [string]$OutputDirectory = '')
    $root = [System.IO.Path]::GetFullPath($RepositoryRoot)
    $selected = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $target = if ([System.IO.Path]::IsPathRooted($selected)) {
        [System.IO.Path]::GetFullPath($selected)
    } else {
        [System.IO.Path]::GetFullPath((Join-Path $root $selected))
    }
    $rootPrefix = $root.TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
    $targetPrefix = $target.TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
    if ($target -eq [System.IO.Path]::GetPathRoot($target) -or $root -eq $target -or
        $rootPrefix.StartsWith($targetPrefix, [StringComparison]::OrdinalIgnoreCase)) {
        throw "构建目录不能覆盖仓库或磁盘根：$target"
    }
    foreach ($name in @('backend', 'ui', 'assets', 'docs', 'tools', 'platform', 'templates', '.git', '.cargo', '.tmp')) {
        $source = Join-Path $root $name
        if ($target -eq $source -or $targetPrefix.StartsWith($source + [System.IO.Path]::DirectorySeparatorChar,
            [StringComparison]::OrdinalIgnoreCase)) {
            throw "构建目录不能落在源码目录：$target"
        }
    }
    $distribution = if (-not $OutputDirectory) { Join-Path $target 'dist-app' } elseif (
        [System.IO.Path]::IsPathRooted($OutputDirectory)) {
        [System.IO.Path]::GetFullPath($OutputDirectory)
    } else {
        [System.IO.Path]::GetFullPath((Join-Path $root $OutputDirectory))
    }
    if (-not $distribution.StartsWith($targetPrefix, [StringComparison]::OrdinalIgnoreCase)) {
        throw "打包产物必须位于选定构建目录内：$distribution（target=$target）"
    }
    foreach ($name in @('release', 'bundles')) {
        $input = Join-Path $target $name
        if ($distribution -eq $input -or $distribution.StartsWith($input + [System.IO.Path]::DirectorySeparatorChar,
            [StringComparison]::OrdinalIgnoreCase)) {
            throw "打包目录不能覆盖构建输入：$distribution"
        }
    }
    return [pscustomobject]@{
        Root = $root
        Target = $target
        Bundles = Join-Path $target 'bundles'
        Distribution = $distribution
        Package = Join-Path $distribution 'crabpad-vline'
        Installer = Join-Path $target 'installer'
        ProductManifest = Join-Path $root 'backend\Cargo.toml'
    }
}

# Remove-Item/cargo clean 前拒绝目录链接；不让清理跟随 junction 删除真实输入。
function Assert-PlainBuildTree {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return }
    $item = Get-Item -LiteralPath $Path -Force
    for ($parent = $item; $null -ne $parent; $parent = $parent.Parent) {
        if ($parent.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
            throw "构建目录含链接，拒绝递归删除：$($parent.FullName)"
        }
    }
    foreach ($child in @(Get-ChildItem -LiteralPath $Path -Recurse -Force)) {
        if ($child.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
            throw "构建目录含链接，拒绝递归删除：$($child.FullName)"
        }
    }
}

function ConvertTo-ProcessArgument {
    param([string]$Value)
    $quoted = New-Object System.Text.StringBuilder
    [void]$quoted.Append('"')
    $slashes = 0
    foreach ($character in $Value.ToCharArray()) {
        if ($character -eq [char]92) { $slashes++; continue }
        if ($character -eq [char]34) {
            [void]$quoted.Append(('\' * ($slashes * 2 + 1)))
        } else {
            [void]$quoted.Append(('\' * $slashes))
        }
        [void]$quoted.Append($character)
        $slashes = 0
    }
    [void]$quoted.Append(('\' * ($slashes * 2)))
    [void]$quoted.Append('"')
    return $quoted.ToString()
}

# GUI 子系统程序也必须等待真实 ExitCode；兼容 PS 5.1，不走 ShellExecute。
function Invoke-WaitedBuildProcess {
    param([string]$FilePath, [string[]]$ArgumentList, [string]$WorkingDirectory)
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $FilePath
    $start.WorkingDirectory = $WorkingDirectory
    $start.UseShellExecute = $false
    $start.Arguments = ($ArgumentList | ForEach-Object { ConvertTo-ProcessArgument $_ }) -join ' '
    $process = [System.Diagnostics.Process]::Start($start)
    try {
        $process.WaitForExit()
        return $process.ExitCode
    } finally { $process.Dispose() }
}
