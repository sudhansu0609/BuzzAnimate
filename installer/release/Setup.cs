// BuzzAnimate's installer for other people's PCs: one .exe holding the app.
//
// Not installer\Setup.cs, which installs *in place* on the machine BuzzAnimate is written on
// and builds it from its sources. This one carries the built app (a zip, as a resource) and
// needs nothing: no Rust, no administrator. It unpacks to %LOCALAPPDATA%\Programs\BuzzAnimate,
// adds the Start menu and Desktop shortcuts, opens .buzz files with it, and is listed in
// Settings > Apps. The same .exe, copied into the folder as Uninstall.exe, removes all of that
// and leaves the person's own settings and films alone.
//
// C# 5: compiled by the csc that ships with Windows (build_release.ps1).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

[assembly: AssemblyTitle("BuzzAnimate Setup")]
[assembly: AssemblyProduct("BuzzAnimate")]
[assembly: AssemblyCompany("Buzzcaf Media")]

static class Setup
{
    const string Name = "BuzzAnimate";
    const string Publisher = "Buzzcaf Media";
    const string UninstallKey = @"Software\Microsoft\Windows\CurrentVersion\Uninstall\BuzzAnimate.Release";
    const string DocClass = "BuzzAnimate.Film";

    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("shell32.dll")] static extern void SHChangeNotify(int what, int flags, IntPtr a, IntPtr b);

    static bool Has(string[] args, string flag)
    {
        foreach (string a in args) if (a == "/" + flag || a == "--" + flag) return true;
        return false;
    }

    static string Value(string[] args, string flag)
    {
        foreach (string a in args) if (a.StartsWith("--" + flag + "=")) return a.Substring(flag.Length + 3).Trim('"');
        return null;
    }

    static string DefaultDir()
    {
        return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs", Name);
    }

    [STAThread]
    static int Main(string[] args)
    {
        try { SetProcessDPIAware(); } catch { }
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        bool quiet = Has(args, "quiet");
        // --files-only: unpack and nothing else (a portable copy, and how the build tries itself out).
        bool filesOnly = Has(args, "files-only");
        string dir = Value(args, "dir") ?? DefaultDir();
        try
        {
            if (Has(args, "uninstall") || Path.GetFileName(Assembly.GetExecutingAssembly().Location).Equals("Uninstall.exe", StringComparison.OrdinalIgnoreCase))
                return Uninstall(quiet);
            if (quiet) { Install(dir, true, filesOnly, null); return 0; }
            Application.Run(new Wizard(dir));
            return Wizard.Result;
        }
        catch (Exception e)
        {
            if (quiet) Console.Error.WriteLine(e.Message);
            else MessageBox.Show(e.Message, Name + " Setup", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }

    static bool Running(string dir)
    {
        foreach (Process p in Process.GetProcessesByName("buzzanimate"))
        {
            try { if (p.MainModule.FileName.StartsWith(dir + "\\", StringComparison.OrdinalIgnoreCase)) return true; } catch { }
        }
        return false;
    }

    internal static void Install(string dir, bool desktop, bool filesOnly, Action<int, string> progress)
    {
        dir = Path.GetFullPath(dir).TrimEnd('\\');
        if (Running(dir)) throw new Exception("BuzzAnimate is open. Save your work, close it, and run Setup again.");
        Directory.CreateDirectory(dir);
        using (Stream packed = Assembly.GetExecutingAssembly().GetManifestResourceStream("app.zip"))
        using (ZipArchive zip = new ZipArchive(packed, ZipArchiveMode.Read))
        {
            int n = 0;
            List<string> files = new List<string>();
            foreach (ZipArchiveEntry entry in zip.Entries)
            {
                n++;
                if (entry.FullName.EndsWith("/")) continue;
                string to = Path.GetFullPath(Path.Combine(dir, entry.FullName.Replace('/', '\\')));
                if (!to.StartsWith(dir + "\\", StringComparison.OrdinalIgnoreCase)) throw new Exception("Bad file in the package: " + entry.FullName);
                Directory.CreateDirectory(Path.GetDirectoryName(to));
                // Whole, then into place: a copy cut short never replaces a good one.
                string part = to + ".new";
                entry.ExtractToFile(part, true);
                if (File.Exists(to)) File.Delete(to);
                File.Move(part, to);
                files.Add(entry.FullName.Replace('/', '\\'));
                if (progress != null) progress(90 * n / zip.Entries.Count, "Copying " + entry.Name);
            }
            // What was put here, so uninstalling takes that and nothing else.
            File.WriteAllLines(Path.Combine(dir, "installed-files.txt"), files.ToArray());
        }
        if (filesOnly) return;
        if (progress != null) progress(92, "Adding shortcuts");
        string exe = Path.Combine(dir, "buzzanimate.exe"), uninstall = Path.Combine(dir, "Uninstall.exe");
        File.Copy(Assembly.GetExecutingAssembly().Location, uninstall, true);
        Shortcut(StartLink(), exe, dir);
        if (desktop) Shortcut(DesktopLink(), exe, dir);

        using (RegistryKey k = Registry.CurrentUser.CreateSubKey(@"Software\Classes\" + DocClass))
        {
            k.SetValue("", "BuzzAnimate film");
            using (RegistryKey i = k.CreateSubKey("DefaultIcon")) i.SetValue("", "\"" + exe + "\",0");
            using (RegistryKey c = k.CreateSubKey(@"shell\open\command")) c.SetValue("", "\"" + exe + "\" \"%1\"");
        }
        using (RegistryKey k = Registry.CurrentUser.CreateSubKey(@"Software\Classes\.buzz")) k.SetValue("", DocClass);
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);

        long bytes = 0;
        foreach (string f in Directory.GetFiles(dir, "*", SearchOption.AllDirectories)) bytes += new FileInfo(f).Length;
        using (RegistryKey k = Registry.CurrentUser.CreateSubKey(UninstallKey))
        {
            k.SetValue("DisplayName", Name);
            k.SetValue("DisplayVersion", FileVersionInfo.GetVersionInfo(exe).ProductVersion ?? "");
            k.SetValue("Publisher", Publisher);
            k.SetValue("InstallLocation", dir);
            k.SetValue("DisplayIcon", exe);
            k.SetValue("UninstallString", "\"" + uninstall + "\"");
            k.SetValue("QuietUninstallString", "\"" + uninstall + "\" --quiet");
            k.SetValue("NoModify", 1, RegistryValueKind.DWord);
            k.SetValue("NoRepair", 1, RegistryValueKind.DWord);
            k.SetValue("EstimatedSize", (int)(bytes / 1024), RegistryValueKind.DWord);
        }
        if (progress != null) progress(100, "Done");
    }

    static string StartLink() { return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), Name + ".lnk"); }
    static string DesktopLink() { return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), Name + ".lnk"); }

    static void Shortcut(string link, string target, string dir)
    {
        Type shell = Type.GetTypeFromProgID("WScript.Shell");
        object sh = Activator.CreateInstance(shell);
        object l = shell.InvokeMember("CreateShortcut", BindingFlags.InvokeMethod, null, sh, new object[] { link });
        Type t = l.GetType();
        t.InvokeMember("TargetPath", BindingFlags.SetProperty, null, l, new object[] { target });
        t.InvokeMember("WorkingDirectory", BindingFlags.SetProperty, null, l, new object[] { dir });
        t.InvokeMember("Save", BindingFlags.InvokeMethod, null, l, null);
    }

    // Only a shortcut that points into `dir` is ours to remove.
    static void RemoveLink(string link, string dir)
    {
        if (!File.Exists(link)) return;
        try
        {
            Type shell = Type.GetTypeFromProgID("WScript.Shell");
            object sh = Activator.CreateInstance(shell);
            object l = shell.InvokeMember("CreateShortcut", BindingFlags.InvokeMethod, null, sh, new object[] { link });
            string target = (string)l.GetType().InvokeMember("TargetPath", BindingFlags.GetProperty, null, l, null);
            if (target.StartsWith(dir + "\\", StringComparison.OrdinalIgnoreCase)) File.Delete(link);
        }
        catch { }
    }

    static int Uninstall(bool quiet)
    {
        string me = Assembly.GetExecutingAssembly().Location;
        string dir = Path.GetDirectoryName(me);
        if (Running(dir)) throw new Exception("BuzzAnimate is open. Save your work, close it, and try again.");
        if (!quiet && MessageBox.Show("Remove BuzzAnimate from this PC?\n\nYour films and your settings are kept.", "Uninstall " + Name, MessageBoxButtons.OKCancel, MessageBoxIcon.Question) != DialogResult.OK) return 0;
        string list = Path.Combine(dir, "installed-files.txt");
        if (File.Exists(list))
        {
            foreach (string f in File.ReadAllLines(list))
            {
                string p = Path.GetFullPath(Path.Combine(dir, f));
                if (p.StartsWith(dir + "\\", StringComparison.OrdinalIgnoreCase)) { try { File.Delete(p); } catch { } }
            }
            // The folders those files were in, when nothing else is left in them.
            List<string> folders = new List<string>();
            foreach (string f in File.ReadAllLines(list))
                for (string d = Path.GetDirectoryName(f); !string.IsNullOrEmpty(d); d = Path.GetDirectoryName(d))
                    if (!folders.Contains(d)) folders.Add(d);
            folders.Sort(delegate (string x, string y) { return y.Length - x.Length; });
            foreach (string d in folders) { try { Directory.Delete(Path.Combine(dir, d), false); } catch { } }
            try { File.Delete(list); } catch { }
        }
        RemoveLink(StartLink(), dir);
        RemoveLink(DesktopLink(), dir);
        try
        {
            using (RegistryKey k = Registry.CurrentUser.OpenSubKey(@"Software\Classes\.buzz", true))
                if (k != null && (string)k.GetValue("") == DocClass) k.SetValue("", "");
            Registry.CurrentUser.DeleteSubKeyTree(@"Software\Classes\" + DocClass, false);
            Registry.CurrentUser.DeleteSubKeyTree(UninstallKey, false);
        }
        catch { }
        SHChangeNotify(0x08000000, 0, IntPtr.Zero, IntPtr.Zero);
        if (!quiet) MessageBox.Show("BuzzAnimate was removed.", "Uninstall " + Name, MessageBoxButtons.OK, MessageBoxIcon.Information);
        // This program is itself in the folder: once it has ended, it goes, and the folder if empty.
        ProcessStartInfo end = new ProcessStartInfo("cmd.exe", "/c ping -n 3 127.0.0.1 >nul & del /q \"" + me + "\" & rd \"" + dir + "\" 2>nul");
        end.CreateNoWindow = true;
        end.UseShellExecute = false;
        end.WorkingDirectory = Path.GetTempPath();
        Process.Start(end);
        return 0;
    }

    class Wizard : Form
    {
        internal static int Result = 1;
        readonly TextBox folder = new TextBox();
        readonly CheckBox desktop = new CheckBox(), launch = new CheckBox();
        readonly ProgressBar bar = new ProgressBar();
        readonly Label status = new Label();
        readonly Button go = new Button(), browse = new Button();
        bool done;

        internal Wizard(string dir)
        {
            Text = "BuzzAnimate Setup";
            Icon = Icon.ExtractAssociatedIcon(Assembly.GetExecutingAssembly().Location);
            AutoScaleMode = AutoScaleMode.Dpi;
            AutoScaleDimensions = new SizeF(96f, 96f);
            ClientSize = new Size(520, 262);
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            Font = new Font("Segoe UI", 9.5f);
            Label title = new Label { Text = "Install BuzzAnimate", Font = new Font("Segoe UI Semibold", 15f), Location = new Point(22, 16), AutoSize = true };
            Label where = new Label { Text = "Install to", Location = new Point(24, 66), AutoSize = true };
            folder.Text = dir; folder.SetBounds(26, 88, 376, 26);
            browse.Text = "Browse\u2026"; browse.SetBounds(410, 87, 86, 28);
            browse.Click += delegate { using (FolderBrowserDialog d = new FolderBrowserDialog()) if (d.ShowDialog(this) == DialogResult.OK) folder.Text = Path.Combine(d.SelectedPath, "BuzzAnimate"); };
            desktop.Text = "Add a shortcut to the desktop"; desktop.Checked = true; desktop.Location = new Point(26, 126); desktop.AutoSize = true;
            launch.Text = "Open BuzzAnimate when done"; launch.Checked = true; launch.Location = new Point(26, 152); launch.AutoSize = true;
            bar.SetBounds(26, 188, 470, 8);
            status.SetBounds(24, 206, 350, 44);
            go.Text = "Install"; go.SetBounds(396, 212, 100, 32);
            go.Click += delegate { if (done) Close(); else Begin(); };
            AcceptButton = go;
            Controls.AddRange(new Control[] { title, where, folder, browse, desktop, launch, bar, status, go });
        }

        void Begin()
        {
            go.Enabled = browse.Enabled = folder.Enabled = desktop.Enabled = false;
            string dir = folder.Text;
            bool desk = desktop.Checked;
            Thread t = new Thread(delegate ()
            {
                string failed = null;
                try { Install(dir, desk, false, delegate (int p, string s) { BeginInvoke(new Action(delegate { bar.Value = p; status.Text = s; })); }); }
                catch (Exception e) { failed = e.Message; }
                BeginInvoke(new Action(delegate
                {
                    go.Enabled = true;
                    if (failed != null) { status.Text = failed; browse.Enabled = folder.Enabled = desktop.Enabled = true; go.Text = "Try again"; return; }
                    Result = 0; done = true; go.Text = "Finish"; status.Text = "BuzzAnimate is installed.";
                    FormClosed += delegate { if (launch.Checked) { try { Process.Start(new ProcessStartInfo(Path.Combine(dir, "buzzanimate.exe")) { WorkingDirectory = dir }); } catch { } } };
                }));
            });
            t.IsBackground = true;
            t.Start();
        }
    }
}
