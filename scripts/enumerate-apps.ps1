param(
  [Parameter(Mandatory = $true)][string]$OutDir,
  [int]$IconSize = 256,
  [switch]$Force
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8

$iconsDir = Join-Path $OutDir 'icons'
New-Item -ItemType Directory -Force -Path $iconsDir | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName PresentationCore, WindowsBase, PresentationFramework, System.Xaml

if (-not ([System.Management.Automation.PSTypeName]'LumenShellIcon').Type) {
  $wpfRefs = @(
    [System.Windows.Media.Imaging.PngBitmapEncoder].Assembly.Location,
    [System.Windows.Media.Imaging.BitmapSource].Assembly.Location,
    [System.Windows.Media.Imaging.IconBitmapDecoder].Assembly.Location,
    [System.Windows.Media.DrawingVisual].Assembly.Location,
    [System.Windows.Int32Rect].Assembly.Location,
    [System.Windows.Markup.IUriContext].Assembly.Location
  ) | Select-Object -Unique
  Add-Type -ReferencedAssemblies $wpfRefs -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Interop;

public static class LumenShellIcon {
  [StructLayout(LayoutKind.Sequential)]
  public struct SIZE { public int cx, cy; public SIZE(int x, int y) { cx = x; cy = y; } }

  [Flags]
  public enum SIIGBF {
    RESIZETOFIT = 0x0, BIGGERSIZE = 0x1, ICONONLY = 0x4, THUMBNAILONLY = 0x8,
    INCACHEONLY = 0x10, CROPTOSQUARE = 0x20, WIDETHUMBNAILS = 0x40,
    ICONBACKGROUND = 0x80, SCALEUP = 0x100
  }

  [ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b")]
  public interface IShellItemImageFactory {
    void GetImage(SIZE size, SIIGBF flags, out IntPtr phbm);
  }

  [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
  static extern void SHCreateItemFromParsingName(string pszPath, IntPtr pbc, ref Guid riid,
    [MarshalAs(UnmanagedType.Interface)] out IShellItemImageFactory ppv);

  [DllImport("gdi32.dll")]
  public static extern bool DeleteObject(IntPtr h);

  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
  static extern IntPtr LoadLibraryExW(string fileName, IntPtr hFile, uint flags);
  [DllImport("kernel32.dll")]
  static extern bool FreeLibrary(IntPtr hModule);
  delegate bool EnumResNameProc(IntPtr hModule, IntPtr lpType, IntPtr lpName, IntPtr lParam);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
  static extern bool EnumResourceNamesW(IntPtr hModule, IntPtr lpType, EnumResNameProc callback, IntPtr lParam);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
  static extern IntPtr FindResourceW(IntPtr hModule, IntPtr lpName, IntPtr lpType);
  [DllImport("kernel32.dll")]
  static extern IntPtr LoadResource(IntPtr hModule, IntPtr hResInfo);
  [DllImport("kernel32.dll")]
  static extern IntPtr LockResource(IntPtr hResData);
  [DllImport("kernel32.dll")]
  static extern uint SizeofResource(IntPtr hModule, IntPtr hResInfo);

  public static IntPtr Get(string parsingName, int px) {
    Guid iid = new Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b");
    IShellItemImageFactory factory;
    SHCreateItemFromParsingName(parsingName, IntPtr.Zero, ref iid, out factory);
    IntPtr hbm;
    try {
      factory.GetImage(new SIZE(px, px), SIIGBF.ICONONLY | SIIGBF.BIGGERSIZE | SIIGBF.SCALEUP, out hbm);
    } finally {
      Marshal.ReleaseComObject(factory);
    }
    return hbm;
  }

  static byte[] CopyResource(IntPtr hModule, IntPtr type, IntPtr name) {
    IntPtr info = FindResourceW(hModule, name, type);
    if (info == IntPtr.Zero) return null;
    uint size = SizeofResource(hModule, info);
    IntPtr data = LockResource(LoadResource(hModule, info));
    if (data == IntPtr.Zero || size == 0) return null;
    byte[] buf = new byte[size];
    Marshal.Copy(data, buf, 0, (int)size);
    return buf;
  }

  // 直接读 PE 里的 RT_GROUP_ICON / RT_ICON，挑面积最大、位深最高的那一帧。
  // 不走 Shell 缩略图缓存：注册的 AUMID 往往指向 48px 旧图，而 exe 本身自带原生 256px。
  public static BitmapSource ExtractExecutable(string exePath) {
    IntPtr h = LoadLibraryExW(exePath, IntPtr.Zero, 0x22); // DATAFILE | IMAGE_RESOURCE
    if (h == IntPtr.Zero) return null;
    try {
      List<IntPtr> groups = new List<IntPtr>();
      EnumResourceNamesW(h, (IntPtr)14, delegate(IntPtr hh, IntPtr type, IntPtr name, IntPtr lp) {
        groups.Add(name);
        return true;
      }, IntPtr.Zero);

      BitmapSource best = null;
      int bestScore = -1;
      foreach (IntPtr g in groups) {
        byte[] grp = CopyResource(h, (IntPtr)14, g);
        if (grp == null || grp.Length < 6) continue;
        int count = BitConverter.ToInt16(grp, 4);
        for (int i = 0; i < count && 6 + i * 14 + 14 <= grp.Length; i++) {
          int o = 6 + i * 14;
          int w = grp[o]; if (w == 0) w = 256;
          int ht = grp[o + 1]; if (ht == 0) ht = 256;
          int planes = BitConverter.ToInt16(grp, o + 4);
          int bits = BitConverter.ToInt16(grp, o + 6);
          int id = BitConverter.ToUInt16(grp, o + 12);
          int score = w * ht * 100 + bits;
          if (score <= bestScore) continue;
          byte[] payload = CopyResource(h, (IntPtr)3, (IntPtr)id);
          if (payload == null || payload.Length == 0) continue;
          try {
            BitmapSource frame = DecodeIconEntry(w, ht, planes, bits, payload);
            if (frame != null) { best = frame; bestScore = score; }
          } catch { }
        }
      }
      return best;
    } finally {
      FreeLibrary(h);
    }
  }

  static BitmapSource DecodeIconEntry(int w, int h, int planes, int bits, byte[] payload) {
    // 256px 帧可能是 PNG 压缩的，直接交给 PNG 解码器。
    if (payload.Length > 8 && payload[0] == 0x89 && payload[1] == 0x50 && payload[2] == 0x4E && payload[3] == 0x47) {
      using (MemoryStream png = new MemoryStream(payload)) {
        PngBitmapDecoder pd = new PngBitmapDecoder(png, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
        return pd.Frames[0];
      }
    }
    // 老式 BMP/DIB 帧：套一层 22 字节的 ICO 头，交给 WPF。
    byte[] ico = new byte[22 + payload.Length];
    ico[2] = 1; ico[4] = 1;
    ico[6] = (byte)(w >= 256 ? 0 : w);
    ico[7] = (byte)(h >= 256 ? 0 : h);
    BitConverter.GetBytes((ushort)planes).CopyTo(ico, 10);
    BitConverter.GetBytes((ushort)bits).CopyTo(ico, 12);
    BitConverter.GetBytes((uint)payload.Length).CopyTo(ico, 14);
    BitConverter.GetBytes((uint)22).CopyTo(ico, 18);
    Buffer.BlockCopy(payload, 0, ico, 22, payload.Length);
    using (MemoryStream ms = new MemoryStream(ico)) {
      IconBitmapDecoder dec = new IconBitmapDecoder(ms, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
      return dec.Frames[0];
    }
  }

  // 读 .ico / .png 素材文件（用于 .bat 启动器的自定义图标），多帧时取最大。
  public static BitmapSource LoadImageFile(string imagePath) {
    BitmapDecoder dec;
    using (FileStream fs = new FileStream(imagePath, FileMode.Open, FileAccess.Read, FileShare.Read)) {
      byte[] bytes = new byte[fs.Length];
      int read = 0, n;
      while (read < bytes.Length && (n = fs.Read(bytes, read, bytes.Length - read)) > 0) read += n;
      if (bytes.Length > 8 && bytes[0] == 0x89 && bytes[1] == 0x50) {
        using (MemoryStream ms = new MemoryStream(bytes)) {
          dec = new PngBitmapDecoder(ms, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
          return Largest(dec);
        }
      }
      using (MemoryStream ms = new MemoryStream(bytes)) {
        dec = new IconBitmapDecoder(ms, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
        return Largest(dec);
      }
    }
  }

  static BitmapSource Largest(BitmapDecoder dec) {
    BitmapSource best = null;
    foreach (BitmapFrame f in dec.Frames) {
      if (best == null || (long)f.PixelWidth * f.PixelHeight > (long)best.PixelWidth * best.PixelHeight) best = f;
    }
    return best;
  }

  /// <summary>
  /// 归一化：用 alpha>=200 的不透明主体定包围盒（淡阴影/外发光不再撑大视觉尺寸），
  /// 以主体中心对齐画布中心，把主体最长边缩放到画布 fill 比例，保留原始边缘和光影。
  /// </summary>
  public static BitmapSource NormalizeBitmap(BitmapSource input, int px, double fill) {
    FormatConvertedBitmap conv = input.Format == PixelFormats.Bgra32
      ? new FormatConvertedBitmap(input, PixelFormats.Bgra32, null, 0)
      : new FormatConvertedBitmap(input, PixelFormats.Bgra32, null, 0);
    int w = conv.PixelWidth, h = conv.PixelHeight;
    byte[] buf = new byte[w * h * 4];
    conv.CopyPixels(buf, w * 4, 0);

    int minX = w, minY = h, maxX = -1, maxY = -1;
    int[] thresholds = new int[] { 200, 128, 16 };
    for (int ti = 0; ti < thresholds.Length && maxX < 0; ti++) {
      int thr = thresholds[ti];
      for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
          if (buf[(y * w + x) * 4 + 3] >= thr) {
            if (x < minX) minX = x;
            if (x > maxX) maxX = x;
            if (y < minY) minY = y;
            if (y > maxY) maxY = y;
          }
        }
      }
    }

    BitmapSource final = conv;
    if (maxX >= 0) {
      double bw = maxX - minX + 1, bh = maxY - minY + 1;
      double scale = (px * fill) / Math.Max(bw, bh);
      TransformedBitmap scaled = new TransformedBitmap(conv, new ScaleTransform(scale, scale));
      double sw = scaled.PixelWidth, sh = scaled.PixelHeight;
      double left = px / 2.0 - (minX + bw / 2.0) * scale;
      double top = px / 2.0 - (minY + bh / 2.0) * scale;
      DrawingVisual dv = new DrawingVisual();
      using (DrawingContext dc = dv.RenderOpen()) {
        dc.DrawImage(scaled, new Rect(left, top, sw, sh));
      }
      RenderTargetBitmap rtb = new RenderTargetBitmap(px, px, 96, 96, PixelFormats.Pbgra32);
      rtb.Render(dv);
      final = rtb;
    }
    return final;
  }

  static void SavePng(BitmapSource source, string outPath) {
    PngBitmapEncoder enc = new PngBitmapEncoder();
    enc.Frames.Add(BitmapFrame.Create(source));
    using (FileStream fs = File.Create(outPath)) { enc.Save(fs); }
  }

  public static void NormalizeToPng(string parsingName, string outPath, int px, double fill) {
    IntPtr hbm = Get(parsingName, px);
    try {
      BitmapSource src = Imaging.CreateBitmapSourceFromHBitmap(
        hbm, IntPtr.Zero, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
      SavePng(NormalizeBitmap(src, px, fill), outPath);
    } finally {
      DeleteObject(hbm);
    }
  }

  // Shell 返回的 256px 画布里，主体实际占多少像素？占满（>=170）说明 Shell 本身给的是高清图，直接用；
  // 只有缩在角落的小图（多见于快捷方式缓存了 48px 旧图标）才绕到 exe / 素材文件。
  public static int ShellSolidMax(string parsingName, int px) {
    IntPtr hbm = Get(parsingName, px);
    try {
      BitmapSource src = Imaging.CreateBitmapSourceFromHBitmap(
        hbm, IntPtr.Zero, Int32Rect.Empty, BitmapSizeOptions.FromEmptyOptions());
      FormatConvertedBitmap conv = new FormatConvertedBitmap(src, PixelFormats.Bgra32, null, 0);
      int w = conv.PixelWidth, h = conv.PixelHeight;
      byte[] buf = new byte[w * h * 4];
      conv.CopyPixels(buf, w * 4, 0);
      int[] thresholds = new int[] { 200, 128, 16 };
      foreach (int thr in thresholds) {
        int minX = w, minY = h, maxX = -1, maxY = -1;
        for (int y = 0; y < h; y++) {
          for (int x = 0; x < w; x++) {
            if (buf[(y * w + x) * 4 + 3] >= thr) {
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        if (maxX >= 0) return Math.Max(maxX - minX + 1, maxY - minY + 1);
      }
      return 0;
    } finally {
      DeleteObject(hbm);
    }
  }

  public static bool NormalizeExecutable(string exePath, string outPath, int px, double fill) {
    BitmapSource src = ExtractExecutable(exePath);
    if (src == null) return false;
    SavePng(NormalizeBitmap(src, px, fill), outPath);
    return true;
  }

  public static bool NormalizeImage(string imagePath, string outPath, int px, double fill) {
    BitmapSource src = LoadImageFile(imagePath);
    if (src == null) return false;
    SavePng(NormalizeBitmap(src, px, fill), outPath);
    return true;
  }
}
'@
}

function Get-AppHash([string]$value) {
  $sha = [Security.Cryptography.SHA1]::Create()
  try {
    $bytes = [Text.Encoding]::UTF8.GetBytes($value)
    return ([BitConverter]::ToString($sha.ComputeHash($bytes)) -replace '-', '').ToLowerInvariant()
  } finally {
    $sha.Dispose()
  }
}

# ─────────── 入口解析：Get-StartApps 的 AppID → 真实 exe / 图标素材 ───────────
$knownFolders = @{
  '6D809377-6AF0-444B-8957-A3773F02200E' = [Environment]::GetFolderPath('ProgramFiles')
  '7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E' = [Environment]::GetFolderPath('ProgramFilesX86')
  '1AC14E77-02E7-4E5D-B744-2EB1AE5198B7' = "$env:SystemRoot\System32"
  'F38BF404-1D43-42F2-9305-67DE0B28FC23' = $env:SystemRoot
}

$lnkByAumid = @{}
$lnkByTarget = @{}
$lnkByName = @{}
$lnks = New-Object System.Collections.Generic.List[object]
$ws = New-Object -ComObject WScript.Shell
$shellApp = $null
$folderCache = @{}
foreach ($dir in @("$env:APPDATA\Microsoft\Windows\Start Menu\Programs", "$env:ProgramData\Microsoft\Windows\Start Menu\Programs")) {
  if (-not (Test-Path -LiteralPath $dir)) { continue }
  foreach ($file in @(Get-ChildItem -LiteralPath $dir -Filter *.lnk -Recurse -ErrorAction SilentlyContinue)) {
    try {
      $sc = $ws.CreateShortcut($file.FullName)
      $target = [Environment]::ExpandEnvironmentVariables([string]$sc.TargetPath)
      $iconLoc = [Environment]::ExpandEnvironmentVariables([string]$sc.IconLocation)
      $aumid = ''
      try {
        if (-not $shellApp) { $shellApp = New-Object -ComObject Shell.Application }
        $folderPath = $file.DirectoryName
        if (-not $folderCache.ContainsKey($folderPath)) { $folderCache[$folderPath] = $shellApp.NameSpace($folderPath) }
        $ns = $folderCache[$folderPath]
        if ($ns) {
          $it = $ns.ParseName($file.Name)
          if ($it) { $aumid = [string]$it.ExtendedProperty('System.AppUserModel.ID') }
        }
      } catch { }
      $rec = [pscustomobject]@{ Path = $file.FullName; Name = $file.BaseName; Target = $target; IconLocation = $iconLoc }
      $lnks.Add($rec)
      if ($aumid) { $lnkByAumid[$aumid.ToLowerInvariant()] = $rec }
      if ($target -and -not $lnkByTarget.ContainsKey($target.ToLowerInvariant())) { $lnkByTarget[$target.ToLowerInvariant()] = $rec }
      if (-not $lnkByName.ContainsKey($file.BaseName.ToLowerInvariant())) { $lnkByName[$file.BaseName.ToLowerInvariant()] = $rec }
    } catch { }
  }
}

$script:appxExeCache = @{}
function Resolve-PackagedExe([string]$id) {
  if ($script:appxExeCache.ContainsKey($id)) { return $script:appxExeCache[$id] }
  $result = $null
  try {
    $family = ($id -split '!', 2)[0]
    $pkg = Get-AppxPackage -ErrorAction SilentlyContinue | Where-Object { $_.PackageFamilyName -eq $family } | Select-Object -First 1
    if ($pkg -and $pkg.InstallLocation) {
      $manifestPath = Join-Path $pkg.InstallLocation 'AppxManifest.xml'
      if (Test-Path -LiteralPath $manifestPath) {
        [xml]$manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8
        $entries = @($manifest.Package.Applications.Application)
        $wantId = ($id -split '!', 2)[1]
        $entry = $entries | Where-Object { $_.Id -eq $wantId } | Select-Object -First 1
        if (-not $entry) { $entry = $entries | Select-Object -First 1 }
        if ($entry -and $entry.Executable) {
          $cand = Join-Path $pkg.InstallLocation ($entry.Executable -replace '/', '\')
          if (Test-Path -LiteralPath $cand -PathType Leaf) { $result = $cand }
        }
      }
    }
  } catch { }
  $script:appxExeCache[$id] = $result
  return $result
}

function Resolve-ExePath([string]$appId, [string]$displayName) {
  if ([string]::IsNullOrWhiteSpace($appId)) { return $null }
  $id = $appId.Trim()
  $low = $id.ToLowerInvariant()
  if ($id -match '^[A-Za-z]:\\' -and $id -match '\.(exe|bat|cmd|lnk)$') {
    if (Test-Path -LiteralPath $id -PathType Leaf) { return $id }
    return $null
  }
  if ($low -eq 'microsoft.windows.explorer') { return (Join-Path $env:WINDIR 'explorer.exe') }
  if ($id -match '!') { return (Resolve-PackagedExe $id) }
  if ($id -match '^\{(?<guid>[^}]+)\}\\(?<rest>.+)$') {
    $g = $Matches.guid.ToUpperInvariant(); $rest = $Matches.rest
    if ($knownFolders.ContainsKey($g) -and $knownFolders[$g]) {
      $cand = Join-Path $knownFolders[$g] $rest
      if ($cand -match '\.exe$' -and (Test-Path -LiteralPath $cand -PathType Leaf)) { return $cand }
    }
    return $null
  }
  if ($low -match '!app$') { return $null } # 打包/UWP，交给 Shell 的高清包资源
  foreach ($key in @($low, $displayName.ToLowerInvariant())) {
    if (-not $key) { continue }
    $rec = $null
    if ($lnkByAumid.ContainsKey($key)) { $rec = $lnkByAumid[$key] }
    elseif ($lnkByName.ContainsKey($key)) { $rec = $lnkByName[$key] }
    if ($rec -and $rec.Target -and $rec.Target -match '\.exe$' -and (Test-Path -LiteralPath $rec.Target -PathType Leaf)) { return $rec.Target }
  }
  $base = [IO.Path]::GetFileNameWithoutExtension($low)
  foreach ($rec in $lnks) {
    if ($rec.Target -match '\.exe$') {
      $tb = [IO.Path]::GetFileNameWithoutExtension($rec.Target).ToLowerInvariant()
      if ($tb -eq $base -and (Test-Path -LiteralPath $rec.Target -PathType Leaf)) { return $rec.Target }
    }
  }
  return $null
}

function Resolve-IconAsset([string]$appId, [string]$displayName) {
  $cands = New-Object System.Collections.Generic.List[string]
  $rec = $null
  if ($lnkByTarget.ContainsKey($appId.ToLowerInvariant())) { $rec = $lnkByTarget[$appId.ToLowerInvariant()] }
  elseif ($lnkByName.ContainsKey($displayName.ToLowerInvariant())) { $rec = $lnkByName[$displayName.ToLowerInvariant()] }
  if ($rec -and $rec.IconLocation) {
    $loc = ($rec.IconLocation -replace ',\s*-?\d+\s*$', '').Trim('"')
    if ($loc -and $loc -match '\.(ico|png)$' -and (Test-Path -LiteralPath $loc -PathType Leaf)) { $cands.Add($loc) }
  }
  # .bat/.cmd 等脚本型启动器：找同级 assets 下名字匹配的 .ico
  if ($appId -match '\.(bat|cmd|vbs)$') {
    $dir = Split-Path -Parent $appId
    if ($dir -and (Test-Path -LiteralPath $dir)) {
      $stem = [IO.Path]::GetFileNameWithoutExtension($appId).ToLowerInvariant()
      $want = @($stem, ($stem -replace '^(run|start|launch)[_\-\s]+', ''), $displayName.ToLowerInvariant().Replace(' ', ''))
      foreach ($sub in @('assets', 'icons', 'resources')) {
        $ad = Join-Path $dir $sub
        if (Test-Path -LiteralPath $ad) {
          foreach ($ico in @(Get-ChildItem -LiteralPath $ad -Filter *.ico -File -ErrorAction SilentlyContinue)) {
            $b = $ico.BaseName.ToLowerInvariant()
            foreach ($w in $want) { if ($w -and ($b -eq $w -or $w.Contains($b) -or $b.Contains($w))) { if (-not $cands.Contains($ico.FullName)) { $cands.Add($ico.FullName) } } }
          }
        }
      }
    }
  }
  foreach ($c in $cands) { if ((Test-Path -LiteralPath $c -PathType Leaf) -and (Get-Item -LiteralPath $c).Length -gt 0) { return $c } }
  return $null
}

$apps = New-Object System.Collections.Generic.List[object]
$seenIds = @{}
$seenNames = @{}
$startApps = @(Get-StartApps)
$statExe = 0; $statAsset = 0; $statShell = 0

foreach ($item in $startApps) {
  $name = [string]$item.Name
  $appId = [string]$item.AppID
  if ([string]::IsNullOrWhiteSpace($name) -or [string]::IsNullOrWhiteSpace($appId)) { continue }
  $name = $name.Trim()
  $appId = $appId.Trim()

  # 丢掉卸载器、文档、网址、帮助文件一类的“不是应用”的入口
  if ($appId -match '^https?://') { continue }
  if ($appId -match '(?i)\.(chm|txt|html?|pdf|url|rtf)$') { continue }
  if ($name -match '^(卸载|Uninstall\b|Steam Support Center\b)') { continue }
  if ($name -match '(?i)(readme|release notes|license agreement|帮助文档|用户手册)') { continue }
  if ($seenIds.ContainsKey($appId)) { continue }
  if ($seenNames.ContainsKey($name)) { continue }

  $seenIds[$appId] = $true
  $seenNames[$name] = $true

  $hash = Get-AppHash $appId
  $pngName = $hash + '.png'
  $pngPath = Join-Path $iconsDir $pngName
  $iconRel = $null
  $iconFrom = 'cache'

  if (-not $Force -and (Test-Path -LiteralPath $pngPath) -and ((Get-Item -LiteralPath $pngPath).Length -gt 0)) {
    $iconRel = 'icons/' + $pngName
  } else {
    $tmpPng = Join-Path $iconsDir ($hash + '.new.png')
    $done = $false
    if (Test-Path -LiteralPath $tmpPng) { Remove-Item -LiteralPath $tmpPng -Force -ErrorAction SilentlyContinue }

    # 先量 Shell 图：多数现代应用 Shell 给的就是满幅高清图（Chrome/夸克/百度网盘/DeepSeek Harness…），
    # 乱换 exe 资源反而会拿到旧标志或单色版。只有 Shell 图缩成一小块时才另找高清源。
    $shellSolid = 0
    try { $shellSolid = [LumenShellIcon]::ShellSolidMax('shell:AppsFolder\' + $appId, $IconSize) } catch { }
    if ($shellSolid -ge 170) {
      try {
        [LumenShellIcon]::NormalizeToPng('shell:AppsFolder\' + $appId, $tmpPng, $IconSize, 0.88)
        if ((Test-Path -LiteralPath $tmpPng) -and ((Get-Item -LiteralPath $tmpPng).Length -gt 0)) { $done = $true; $iconFrom = 'shell' }
      } catch { }
    } else {
      $exe = Resolve-ExePath $appId $name
      if ($exe) {
        try {
          if ([LumenShellIcon]::NormalizeExecutable($exe, $tmpPng, $IconSize, 0.88)) { $done = $true; $iconFrom = 'exe' }
        } catch { }
      }
      if (-not $done) {
        $asset = Resolve-IconAsset $appId $name
        if ($asset) {
          try {
            if ([LumenShellIcon]::NormalizeImage($asset, $tmpPng, $IconSize, 0.88)) { $done = $true; $iconFrom = 'asset' }
          } catch { }
        }
      }
    }
    if (-not $done) {
      try {
        [LumenShellIcon]::NormalizeToPng('shell:AppsFolder\' + $appId, $tmpPng, $IconSize, 0.88)
        if ((Test-Path -LiteralPath $tmpPng) -and ((Get-Item -LiteralPath $tmpPng).Length -gt 0)) { $done = $true; $iconFrom = 'shell' }
      } catch { }
    }
    if ($done) {
      Move-Item -LiteralPath $tmpPng -Destination $pngPath -Force
      if ((Get-Item -LiteralPath $pngPath).Length -gt 0) { $iconRel = 'icons/' + $pngName }
      switch ($iconFrom) { 'exe' { $statExe++ } 'asset' { $statAsset++ } default { $statShell++ } }
    }
  }

  $targetPath = $null
  try { $targetPath = Resolve-ExePath $appId $name } catch { }
  $apps.Add([pscustomobject]@{
    name     = $name
    appId    = $appId
    icon     = $iconRel
    iconFrom = $iconFrom
    target   = $targetPath
  })
}

$payload = [pscustomobject]@{
  generatedAt = (Get-Date).ToString('o')
  iconVersion = 3
  count       = $apps.Count
  apps        = $apps
}

$jsonPath = Join-Path $OutDir 'apps.json'
$tmpPath = $jsonPath + '.tmp'
[IO.File]::WriteAllText($tmpPath, ($payload | ConvertTo-Json -Depth 4), (New-Object Text.UTF8Encoding($false)))
Move-Item -LiteralPath $tmpPath -Destination $jsonPath -Force
Write-Output ("OK {0} (exe={1} asset={2} shell={3})" -f $apps.Count, $statExe, $statAsset, $statShell)
