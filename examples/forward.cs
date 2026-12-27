public class Forward {
    public static int Collision(int[] read, int[] Read) => diff(Read, read);
    public static int diff(int[] a, int[] b) => a[0] + b.Length;
    public static int Run(int i, int[] a) => Mix(a, i++, a, a[i]);
    public static int Mix(int[] x, int old, int[] y, int next) => x[old] + y.Length + next;
    public static int Guarded(int[] a) => a.Length == 0 ? 42 : Run(0, a);
    public static int Reverse(int[] a, int[] b) => Diff(b, a);
    public static int Diff(int[] a, int[] b) => a[0] - b[0];
    public static int Empty(int[] a) => Last(a, a, 7);
    public static int Last(int[] x, int[] y, int n) => n;
    public static double Relay(bool[] flags, float[] x, double[] y) => Scale(PickValue(flags, x, y), 1);
    public static double PickValue(bool[] f, float[] x, double[] y) => f[0] ? (double)x[0] : y[0];
    public static double Scale(double value, double n) => value * n;
    public static int Fault(int[] a, int i, int j, int z) => Divide(a[i], a, a[j], z);
    public static int Later(int[] a, int i, int z) => Divide(a[i], a, 1 / z, z);
    public static int Divide(int x, int[] a, int y, int z) => (x + y) / z;
}
