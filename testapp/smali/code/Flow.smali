.class public Lt/smali/Flow;
.super Ljava/lang/Object;
.source ""

.field static count:I

# A loop entered at two places (irreducible): no blocks and loops, so labels and goto.

.method public static twoHeads(I)I
    .registers 1
    if-eqz p0, :b
    :a
    add-int/lit8 p0, p0, 0x1
    :b
    add-int/lit8 p0, p0, 0x2
    if-nez p0, :a
    return p0
.end method

# Two cases to one target, written once.
.method public static shared(I)I
    .registers 1
    packed-switch p0, :tbl
    const/4 p0, 0x0
    return p0
    :one
    const/4 p0, 0x1
    return p0
    :tbl
    .packed-switch 0x1
        :one
        :one
    .end packed-switch
.end method

# An `if` going where it falls through: no test written.
.method public static same(I)I
    .registers 2
    if-eqz p0, :next
    :next
    return p0
.end method

# Two ranges with one handler around a call that may throw outside them: one `try`
# each, the call between them in none.
.method public static gap(Ljava/lang/Object;)I
    .registers 2
    :a
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    :b
    invoke-virtual {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    :c
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    :d
    return v0
    .catchall {:a .. :b} :h
    .catchall {:c .. :d} :h
    :h
    move-exception v0
    const/4 v0, 0
    return v0
.end method

# A catch of Throwable and a catch-all after it: the second is never taken, one `catch`.
.method public static twice(Ljava/lang/Object;)I
    .registers 2
    :a
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    :b
    return v0
    .catch Ljava/lang/Throwable; {:a .. :b} :h
    .catchall {:a .. :b} :g
    :h
    const/4 v0, 3
    return v0
    :g
    const/4 v0, 4
    return v0
.end method

# A line between two statements of one range: one `try`, the line in it.
.method public static lines(Ljava/lang/Object;)V
    .registers 1
    :a
    .line 7
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    .line 8
    invoke-virtual {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    :b
    return-void
    .catchall {:a .. :b} :h
    :h
    return-void
.end method

# A `new` and its constructor call in one range: one statement, in a `try`.
.method public static make()Ljava/lang/Object;
    .registers 1
    :a
    new-instance v0, Ljava/lang/Object;
    invoke-direct {v0}, Ljava/lang/Object;-><init>()V
    :b
    return-object v0
    .catchall {:a .. :b} :h
    :h
    const/4 v0, 0
    return-object v0
.end method

# A release throwing back into its handler, which is entered from two places: blocks,
# with that throw noted rather than caught.
.method public static release(Ljava/lang/Object;Z)V
    .registers 2
    if-eqz p1, :x
    :h
    const/4 p1, 0
    :x
    monitor-exit p0
    :end
    return-void
    .catchall {:x .. :end} :h
.end method

# A loop never left: no block around it, no last `continue`, no label.
.method public static spin(I)V
    .registers 1
    :top
    add-int/lit8 p0, p0, 1
    goto :top
.end method

# A field of this class set by its name; by its class where a parameter hides it.
.method static reset()V
    .registers 1
    const/4 v0, 0x0
    sput v0, Lt/smali/Flow;->count:I
    return-void
.end method

.method static setCount(I)V
    .registers 1
    .param p0, "count"
    sput p0, Lt/smali/Flow;->count:I
    return-void
.end method

# Arrays of one-byte items, filled right after their `new`.
.method static bytes()[B
    .registers 1
    const/4 v0, 0x3
    new-array v0, v0, [B
    fill-array-data v0, :data
    return-object v0
    :data
    .array-data 1
        0x1t
        -0x1t
        0x7ft
    .end array-data
.end method

.method static flags()[Z
    .registers 1
    const/4 v0, 0x2
    new-array v0, v0, [Z
    fill-array-data v0, :data
    return-object v0
    :data
    .array-data 1
        0x0t
        0x1t
    .end array-data
.end method

# A bridge doing more than the one call it stands for stays.
.method public name()Ljava/lang/String;
    .registers 2
    const-string v0, "n"
    return-object v0
.end method

.method public synthetic bridge name()Ljava/lang/Object;
    .registers 2
    invoke-virtual {p0}, Lt/smali/Flow;->name()Ljava/lang/String;
    invoke-virtual {p0}, Lt/smali/Flow;->name()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method

# A bridge taking other parameter types stands for a generic signature: it stays.
.method public take(Ljava/lang/String;)V
    .registers 2
    return-void
.end method

.method public synthetic bridge take(Ljava/lang/Object;)V
    .registers 2
    check-cast p1, Ljava/lang/String;
    invoke-virtual {p0, p1}, Lt/smali/Flow;->take(Ljava/lang/String;)V
    return-void
.end method

# A NaN of other bits than Java's own is written by its bits.
.method static oddNaN()F
    .registers 1
    const v0, 0x7fc00001
    return v0
.end method

.method static oddNaNs()[F
    .registers 1
    const/4 v0, 0x1
    new-array v0, v0, [F
    fill-array-data v0, :data
    return-object v0
    :data
    .array-data 4
        0x7fc00001
    .end array-data
.end method

# A try range starting at the fill: the `new` and the fill stay apart.
.method static fillInTry()[I
    .registers 2
    const/4 v0, 0x1
    new-array v0, v0, [I
    :start
    fill-array-data v0, :data
    :end
    return-object v0
    :handler
    move-exception v1
    const/4 v0, 0x0
    return-object v0
    .catchall {:start .. :end} :handler
    :data
    .array-data 4
        0x7
    .end array-data
.end method

# Not bridges a compiler writes: they stay. Private; calling itself; calling a private
# method; static.
.method public label()Ljava/lang/String;
    .registers 2
    const-string v0, "l"
    return-object v0
.end method

.method private synthetic bridge label()Ljava/lang/Object;
    .registers 2
    invoke-virtual {p0}, Lt/smali/Flow;->label()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method

.method public synthetic bridge again()V
    .registers 1
    invoke-virtual {p0}, Lt/smali/Flow;->again()V
    return-void
.end method

.method private hid()Ljava/lang/String;
    .registers 2
    const-string v0, "h"
    return-object v0
.end method

.method public synthetic bridge hid()Ljava/lang/Object;
    .registers 2
    invoke-direct {p0}, Lt/smali/Flow;->hid()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method

.method public static pick()Ljava/lang/String;
    .registers 1
    const-string v0, "p"
    return-object v0
.end method

.method public static synthetic bridge pick()Ljava/lang/Object;
    .registers 1
    invoke-static {}, Lt/smali/Flow;->pick()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method
