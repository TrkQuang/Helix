param(
    [Parameter(Mandatory = $false)]
    [int[]]$ProcessId,
    [Parameter(Mandatory = $false)]
    [string]$ProcessName,
    [switch]$AsJson
)

$ErrorActionPreference = 'Stop'

$code = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public class HelixTokenVerifier {
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern IntPtr OpenProcess(uint desiredAccess, bool inheritHandle, uint processId);
    [DllImport("advapi32.dll", SetLastError = true)]
    public static extern bool OpenProcessToken(IntPtr processHandle, uint desiredAccess, out IntPtr tokenHandle);
    [DllImport("advapi32.dll", SetLastError = true)]
    public static extern bool GetTokenInformation(IntPtr tokenHandle, int infoClass, IntPtr info, int infoLen, out int returnLen);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    public static extern bool ConvertSidToStringSidW(IntPtr sid, out IntPtr strSid);
    [DllImport("advapi32.dll", SetLastError = true)]
    public static extern IntPtr GetSidSubAuthorityCount(IntPtr sid);
    [DllImport("advapi32.dll", SetLastError = true)]
    public static extern IntPtr GetSidSubAuthority(IntPtr sid, uint subAuthority);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    public static extern bool LookupPrivilegeNameW(string systemName, ref LUID luid, StringBuilder name, ref int cchName);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool IsProcessInJob(IntPtr processHandle, IntPtr jobHandle, out bool inJob);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool GetProcessMitigationPolicy(IntPtr processHandle, int policy, out uint flags, int length);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool GetProcessHandleCount(IntPtr processHandle, out uint handleCount);
    [DllImport("kernel32.dll")]
    public static extern IntPtr LocalFree(IntPtr hMem);
    [DllImport("kernel32.dll")]
    public static extern bool CloseHandle(IntPtr h);

    [StructLayout(LayoutKind.Sequential)]
    public struct LUID { public uint LowPart; public int HighPart; }
    [StructLayout(LayoutKind.Sequential)]
    public struct LUID_AND_ATTRIBUTES { public LUID Luid; public uint Attributes; }
    [StructLayout(LayoutKind.Sequential)]
    public struct SID_AND_ATTRIBUTES { public IntPtr Sid; public uint Attributes; }

    public class Report {
        public uint Pid;
        public bool IsAppContainer;
        public string AppContainerSid;
        public string UserSid;
        public uint IntegrityRid;
        public string IntegrityLabel;
        public int CapabilityCount;
        public string[] CapabilitySids;
        public int PrivilegeCount;
        public string[] EnabledPrivileges;
        public bool InJobObject;
        public bool StrictHandleCheck;
        public bool NoChildProcess;
        public uint HandleCount;
        public string Error;
    }

    static string SidToStr(IntPtr sid) {
        if (sid == IntPtr.Zero) return null;
        IntPtr strPtr;
        if (!ConvertSidToStringSidW(sid, out strPtr)) return null;
        try { return Marshal.PtrToStringUni(strPtr); }
        finally { LocalFree(strPtr); }
    }

    static byte[] QueryToken(IntPtr token, int infoClass) {
        int needed = 0;
        GetTokenInformation(token, infoClass, IntPtr.Zero, 0, out needed);
        if (needed <= 0) return null;
        IntPtr buf = Marshal.AllocHGlobal(needed);
        try {
            if (!GetTokenInformation(token, infoClass, buf, needed, out needed)) return null;
            byte[] data = new byte[needed];
            Marshal.Copy(buf, data, 0, needed);
            return data;
        } finally {
            Marshal.FreeHGlobal(buf);
        }
    }

    static IntPtr QueryTokenPtr(IntPtr token, int infoClass, out int len) {
        len = 0;
        GetTokenInformation(token, infoClass, IntPtr.Zero, 0, out len);
        if (len <= 0) return IntPtr.Zero;
        IntPtr buf = Marshal.AllocHGlobal(len);
        if (!GetTokenInformation(token, infoClass, buf, len, out len)) {
            Marshal.FreeHGlobal(buf);
            len = 0;
            return IntPtr.Zero;
        }
        return buf;
    }

    static string IntegrityName(uint rid) {
        switch (rid) {
            case 0x0000: return "Untrusted (0x0000)";
            case 0x1000: return "Low (0x1000)";
            case 0x2000: return "Medium (0x2000)";
            case 0x2100: return "MediumPlus (0x2100)";
            case 0x3000: return "High (0x3000)";
            case 0x4000: return "System (0x4000)";
            default: return string.Format("RID(0x{0:X4})", rid);
        }
    }

    public static Report Inspect(uint pid) {
        var r = new Report { Pid = pid, CapabilitySids = new string[0], EnabledPrivileges = new string[0] };
        IntPtr hProc = OpenProcess(0x1000 /* PROCESS_QUERY_LIMITED_INFORMATION */, false, pid);
        if (hProc == IntPtr.Zero) {
            r.Error = "OpenProcess failed: " + Marshal.GetLastWin32Error();
            return r;
        }
        try {
            IntPtr hTok;
            if (!OpenProcessToken(hProc, 0x0008 /* TOKEN_QUERY */, out hTok)) {
                r.Error = "OpenProcessToken failed: " + Marshal.GetLastWin32Error();
                return r;
            }
            try {
                // TokenIsAppContainer (29)
                var acBytes = QueryToken(hTok, 29);
                if (acBytes != null && acBytes.Length >= 4) r.IsAppContainer = BitConverter.ToUInt32(acBytes, 0) != 0;

                // TokenAppContainerSid (31)
                if (r.IsAppContainer) {
                    int len; IntPtr p = QueryTokenPtr(hTok, 31, out len);
                    if (p != IntPtr.Zero) {
                        try { r.AppContainerSid = SidToStr(Marshal.ReadIntPtr(p)); }
                        finally { Marshal.FreeHGlobal(p); }
                    }
                }

                // TokenUser (1)
                {
                    int len; IntPtr p = QueryTokenPtr(hTok, 1, out len);
                    if (p != IntPtr.Zero) {
                        try { r.UserSid = SidToStr(Marshal.ReadIntPtr(p)); }
                        finally { Marshal.FreeHGlobal(p); }
                    }
                }

                // TokenIntegrityLevel (25)
                {
                    int len; IntPtr p = QueryTokenPtr(hTok, 25, out len);
                    if (p != IntPtr.Zero) {
                        try {
                            IntPtr sid = Marshal.ReadIntPtr(p);
                            byte cnt = Marshal.ReadByte(GetSidSubAuthorityCount(sid));
                            if (cnt > 0) r.IntegrityRid = (uint)Marshal.ReadInt32(GetSidSubAuthority(sid, (uint)(cnt - 1)));
                            r.IntegrityLabel = IntegrityName(r.IntegrityRid);
                        } finally { Marshal.FreeHGlobal(p); }
                    }
                }

                // TokenCapabilities (30)
                {
                    int len; IntPtr p = QueryTokenPtr(hTok, 30, out len);
                    if (p != IntPtr.Zero) {
                        try {
                            int cnt = Marshal.ReadInt32(p);
                            r.CapabilityCount = cnt;
                            var caps = new List<string>();
                            IntPtr cur = IntPtr.Add(p, IntPtr.Size); // aligned TOKEN_GROUPS.Groups
                            for (int i = 0; i < cnt; i++) {
                                var sa = Marshal.PtrToStructure<SID_AND_ATTRIBUTES>(cur);
                                cur = IntPtr.Add(cur, Marshal.SizeOf<SID_AND_ATTRIBUTES>());
                                string s = SidToStr(sa.Sid);
                                if (s != null) caps.Add(s);
                            }
                            r.CapabilitySids = caps.ToArray();
                        } finally { Marshal.FreeHGlobal(p); }
                    }
                }

                // TokenPrivileges (3)
                {
                    int len; IntPtr p = QueryTokenPtr(hTok, 3, out len);
                    if (p != IntPtr.Zero) {
                        try {
                            int cnt = Marshal.ReadInt32(p);
                            r.PrivilegeCount = cnt;
                            var enabled = new List<string>();
                            IntPtr cur = IntPtr.Add(p, 4);
                            for (int i = 0; i < cnt; i++) {
                                var la = Marshal.PtrToStructure<LUID_AND_ATTRIBUTES>(cur);
                                cur = IntPtr.Add(cur, Marshal.SizeOf<LUID_AND_ATTRIBUTES>());
                                if ((la.Attributes & 0x00000002u) != 0) {
                                    var sb = new StringBuilder(128);
                                    int cch = sb.Capacity;
                                    if (LookupPrivilegeNameW(null, ref la.Luid, sb, ref cch)) {
                                        enabled.Add(sb.ToString());
                                    }
                                }
                            }
                            r.EnabledPrivileges = enabled.ToArray();
                        } finally { Marshal.FreeHGlobal(p); }
                    }
                }
            } finally {
                CloseHandle(hTok);
            }

            bool inJob = false;
            if (IsProcessInJob(hProc, IntPtr.Zero, out inJob)) r.InJobObject = inJob;

            uint strictFlags = 0;
            if (GetProcessMitigationPolicy(hProc, 3 /* ProcessStrictHandleCheckPolicy */, out strictFlags, 4)) {
                r.StrictHandleCheck = (strictFlags & 1u) != 0;
            }
            uint childFlags = 0;
            if (GetProcessMitigationPolicy(hProc, 13 /* ProcessChildProcessPolicy */, out childFlags, 4)) {
                r.NoChildProcess = (childFlags & 1u) != 0;
            }
            uint hc = 0;
            if (GetProcessHandleCount(hProc, out hc)) r.HandleCount = hc;
        } finally {
            CloseHandle(hProc);
        }
        return r;
    }
}
'@

Add-Type -TypeDefinition $code -ErrorAction Stop

$pids = @()
if ($ProcessId) { $pids += $ProcessId }
if ($ProcessName) {
    $procs = Get-Process -Name $ProcessName -ErrorAction SilentlyContinue
    if ($procs) { $pids += ($procs | Select-Object -ExpandProperty Id) }
}
$pids = $pids | Select-Object -Unique
if (-not $pids -or $pids.Count -eq 0) {
    Write-Error "No matching processes found."
    exit 1
}

$reports = foreach ($p in $pids) {
    [HelixTokenVerifier]::Inspect([uint32]$p)
}

if ($AsJson) {
    $reports | ConvertTo-Json -Depth 4
} else {
    foreach ($rep in $reports) {
        if ($rep.Error) {
            Write-Output ("PID={0} ERROR={1}" -f $rep.Pid, $rep.Error)
        } else {
            $sidStr = if ($rep.AppContainerSid) { $rep.AppContainerSid } else { "none" }
            Write-Output ("PID={0} IsAppContainer={1} SID={2} Integrity={3} Caps={4} EnabledPrivs=[{5}] InJob={6} StrictHandle={7} NoChildProc={8} Handles={9}" -f `
                $rep.Pid, $rep.IsAppContainer, $sidStr, $rep.IntegrityLabel, `
                $rep.CapabilityCount, ($rep.EnabledPrivileges -join ","), `
                $rep.InJobObject, $rep.StrictHandleCheck, $rep.NoChildProcess, $rep.HandleCount)
        }
    }
}
