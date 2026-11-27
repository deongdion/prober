import com.android.tools.smali.smali.Smali;
import com.android.tools.smali.smali.SmaliOptions;
import java.util.Arrays;

/** Assembles smali files into one dex: Asm <out.dex> <api> <files...> */
public class Asm {
    public static void main(String[] a) throws Exception {
        SmaliOptions o = new SmaliOptions();
        o.outputDexFile = a[0];
        o.apiLevel = Integer.parseInt(a[1]);
        System.exit(Smali.assemble(o, Arrays.asList(a).subList(2, a.length)) ? 0 : 1);
    }
}
