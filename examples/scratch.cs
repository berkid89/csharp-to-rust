public class Scratch {
    public static int Run(int[] output, int n) {
        int[] a = new int[n];
        output[0] = a.Length;
        return Mix(a, a, output);
    }
    public static int Mix(int[] a, int[] b, int[] output) {
        a[0] += (b[0] = 5);
        output[1] = b[0];
        return a[0]++;
    }
    public static int Fresh(int count) {
        int sum = 0;
        for (int i = 0; i < count; i++) {
            int[] a = new int[1];
            sum += ++a[0];
            if (i == 1) continue;
            a[0] = 99;
        }
        return sum;
    }
    public static int Probe(int[] trace, int n, int i, bool take, bool compound) {
        trace[0] = 1;
        if (take) {
            int[] a = new int[n];
            trace[0] = 2;
            if (compound) a[i] += (trace[1] = 3);
            else a[i] = (trace[1] = 3);
            return a[i];
        }
        return 42;
    }
    public static bool Flag() { bool[] a = new bool[1]; return a[0]; }
    public static float Single() { float[] a = new float[1]; return a[0]; }
    public static double Wide() { double[] a = new double[1]; return a[0]; }
}
