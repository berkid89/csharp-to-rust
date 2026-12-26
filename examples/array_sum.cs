public class DataSum {
    public static int Sum(int[] a) {
        int total = 0;
        for (int i = 0; i < a.Length; i++) total += a[i];
        return total;
    }
}
