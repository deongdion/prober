import java.io.StringWriter;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.Enumeration;

import com.android.tools.smali.baksmali.Adaptors.ClassDefinition;
import com.android.tools.smali.baksmali.BaksmaliOptions;
import com.android.tools.smali.baksmali.formatter.BaksmaliWriter;
import com.android.tools.smali.dexlib2.dexbacked.DexBackedClassDef;
import com.android.tools.smali.dexlib2.dexbacked.DexBackedDexFile;

/**
 * Writes the smali of every class of a dex (or of each classes*.dex in an apk) as the
 * reference's smali view does: default options, one class definition at a time.
 * Usage: java -cp jadx-all.jar Oracle.java <input> <outDir> [limit]
 * Output: <outDir>/<dexName>/<n>.smali (n: the class def's index), and index.txt with
 * "n<TAB>descriptor" lines.
 */
public class Oracle {
    public static void main(String[] args) throws Exception {
        Path input = Paths.get(args[0]);
        Path out = Paths.get(args[1]);
        int limit = args.length > 2 ? Integer.parseInt(args[2]) : Integer.MAX_VALUE;
        String name = input.getFileName().toString();
        if (name.endsWith(".dex")) {
            write(Files.readAllBytes(input), out.resolve(name), limit);
            return;
        }
        try (ZipFile zip = new ZipFile(input.toFile())) {
            Enumeration<? extends ZipEntry> entries = zip.entries();
            while (entries.hasMoreElements()) {
                ZipEntry e = entries.nextElement();
                String n = e.getName();
                if (n.matches("classes\\d*\\.dex")) {
                    write(zip.getInputStream(e).readAllBytes(), out.resolve(n), limit);
                }
            }
        }
    }

    static void write(byte[] dex, Path dir, int limit) throws Exception {
        Files.createDirectories(dir);
        DexBackedDexFile file = new DexBackedDexFile(null, dex);
        StringBuilder index = new StringBuilder();
        int n = 0;
        for (DexBackedClassDef cls : file.getClasses()) {
            if (n >= limit) break;
            StringWriter text = new StringWriter();
            try {
                new ClassDefinition(new BaksmaliOptions(), cls).writeTo(new BaksmaliWriter(text));
            } catch (Exception ex) {
                text.append("Error generating smali code: ").append(String.valueOf(ex.getMessage()));
            }
            Files.write(dir.resolve(n + ".smali"), text.toString().getBytes(StandardCharsets.UTF_8));
            index.append(n).append('\t').append(cls.getType()).append('\n');
            n++;
        }
        Files.write(dir.resolve("index.txt"), index.toString().getBytes(StandardCharsets.UTF_8));
    }
}
