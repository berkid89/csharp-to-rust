public class Cells {
    public static int Run(int[] a) => Mix(a, a);
    public static int Mix(int[] a, int[] b) => a[0] += (b[0] = 5);
    public static int Observe(int[] a, int[] b) => Set(a) + b[0];
    public static int Set(int[] a) => a[0] = 6;
    public static int Pair(int[] a) => a[0]++ + ++a[0];
    public static int Down(int[] a) => a[0]-- - --a[0];
    public static int Order(int[] a, int i) => a[i++] = i;
    public static int Guard(int[] a, bool take) => take ? a[0]++ : 42;
    public static bool Flag(bool[] a, bool take) => take && (a[0] = true);
    public static float Single(float[] a) => a[0]++;
    public static double Wide(double[] a, float n) => a[0] = n;
    public static double Rem(double[] a, double n) => a[0] %= n;
    public static int Steps(int[] a, int stop) {
        int guard = 0;
        for (int i = 0; i < 5 && guard < 8; a[0] += ++i) {
            guard++;
            if (i == 0) continue;
            if (i == stop) break;
            if (i == 3) return a[0];
        }
        return a[0];
    }
    public static int Simple(int[] a, int i, int[] b, int z) => a[i] = Set(b) / z;
    public static int Compound(int[] a, int i, int[] b, int z) => a[i] += Set(b) / z;
    public static int Update(int[] a, int i, int[] b) { b[0] *= 2; return a[i]--; }
    public static int Divide(int[] a, int z) => a[0] /= z;
    public static int Modulo(int[] a, int z) => a[0] %= z;
}
