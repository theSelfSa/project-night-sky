// A blank window that writes down the side-button messages that really reach it.
using System.Drawing;
using System.IO;
using System.Windows.Forms;
public class Rec : Form {
  string file;
  public Rec(string f) { file = f; Text = "Project Night Sky test window"; Size = new Size(420, 240); StartPosition = FormStartPosition.CenterScreen; TopMost = true; Shown += (s, e) => Activate(); }
  protected override void WndProc(ref Message m) {
    if (m.Msg == 0x020B) File.AppendAllText(file, "xdown\n");
    if (m.Msg == 0x020C) File.AppendAllText(file, "xup\n");
    if (m.Msg == 0x0319 && ((m.LParam.ToInt64() >> 16) & 0xFFF) == 1) File.AppendAllText(file, "back\n");
    base.WndProc(ref m);
  }
  [System.STAThread] static void Main(string[] a) { Application.Run(new Rec(a[0])); }
}
