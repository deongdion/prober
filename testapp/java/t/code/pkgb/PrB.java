package t.code.pkgb;

import t.code.pkga.PrA;

// A subclass of another package: within its nested classes the protected overload is a
// candidate too, so an argument going to the public one is cast.
public class PrB extends PrA {
    public int run(final String s) {
        Runnable r = new Runnable() {
            int got;
            public void run() {
                got = PrB.this.m((Object) null) + PrB.this.m((Object) s);
            }
        };
        r.run();
        return 0;
    }
}
