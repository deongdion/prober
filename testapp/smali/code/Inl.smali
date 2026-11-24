# Values read once (restructure mode): written where they are read, grouped as an
# operand; not past an instruction that could see the difference.
.class public Lt/smali/Inl;
.super Ljava/lang/Object;
.field static n:I
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public static sum(II)I
    .registers 3
    add-int v0, p0, p1
    mul-int/lit8 v0, v0, 0x2
    return v0
.end method
.method public static chain(Ljava/lang/Object;)Ljava/lang/String;
    .registers 2
    invoke-virtual {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    move-result-object v0
    invoke-virtual {v0}, Ljava/lang/String;->trim()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method
.method public static stays([I)I
    .registers 3
    const/4 v1, 0x0
    aget v0, p0, v1
    const/4 v1, 0x5
    sput v1, Lt/smali/Inl;->n:I
    return v0
.end method
.method public static test(Ljava/lang/Object;)I
    .registers 2
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    if-lez v0, :neg
    const/4 v0, 0x1
    return v0
    :neg
    const/4 v0, 0x0
    return v0
.end method
.field static e:Ljava/lang/RuntimeException;
.method public static twice(II)I
    .registers 3
    add-int v0, p0, p1
    sput v0, Lt/smali/Inl;->n:I
    return v0
.end method
.method public static shadow(I)I
    .registers 2
    add-int/lit8 v0, p0, 0x1
    add-int/lit8 p0, p0, 0x2
    add-int v0, v0, p0
    return v0
.end method
.method public static thrower()V
    .registers 1
    sget-object v0, Lt/smali/Inl;->e:Ljava/lang/RuntimeException;
    throw v0
.end method
.method public static tried(Ljava/lang/Object;)I
    .registers 2
    :a
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    add-int/lit8 v0, v0, 0x1
    :b
    .catchall {:a .. :b} :h
    return v0
    :h
    const/4 v0, 0x0
    return v0
.end method
.method public static elem([I)I
    .registers 3
    const/4 v1, 0x0
    aget v0, p0, v1
    return v0
.end method
.method public static merged(I)I
    .registers 3
    add-int/lit8 v0, p0, 0x1
    sput v0, Lt/smali/Inl;->n:I
    if-lez p0, :x
    const/4 v0, 0x2
    :x
    return v0
.end method
.field fld:I
.field static arr:[I
.method public static a()Ljava/lang/String;
    .registers 1
    const/4 v0, 0x0
    return-object v0
.end method
.method public static idx()I
    .registers 1
    const/4 v0, 0x0
    return v0
.end method
.method public static f(Ljava/lang/String;I)V
    .registers 2
    return-void
.end method
.method public static take(Ljava/lang/String;)V
    .registers 1
    return-void
.end method
.method public static pick(Ljava/lang/Object;)V
    .registers 1
    return-void
.end method
.method public static pick(Ljava/lang/String;)V
    .registers 1
    return-void
.end method
# A call not moved past a field set though a value after it goes in.
.method public order(I)V
    .registers 4
    invoke-static {}, Lt/smali/Inl;->a()Ljava/lang/String;
    move-result-object v0
    add-int/lit8 v1, p1, 0x1
    iput p1, p0, Lt/smali/Inl;->fld:I
    invoke-static {v0, v1}, Lt/smali/Inl;->f(Ljava/lang/String;I)V
    return-void
.end method
# A set: the array and index before the value.
.method public static put()V
    .registers 3
    invoke-static {}, Lt/smali/Inl;->idx()I
    move-result v0
    sget-object v1, Lt/smali/Inl;->arr:[I
    invoke-static {}, Lt/smali/Inl;->idx()I
    move-result v2
    aput v0, v1, v2
    return-void
.end method
# Read again in another block.
.method public static again(Ljava/lang/Object;Z)V
    .registers 3
    invoke-virtual {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    move-result-object v0
    invoke-static {v0}, Lt/smali/Inl;->take(Ljava/lang/String;)V
    if-eqz p1, :e
    invoke-static {v0}, Lt/smali/Inl;->take(Ljava/lang/String;)V
    :e
    return-void
.end method
# A loop variable written between.
.method public static loop(I)I
    .registers 3
    const/4 v1, 0x0
    :top
    add-int/lit8 v0, p0, 0x1
    mul-int/lit8 p0, p0, 0x2
    add-int/2addr v1, v0
    if-lez p0, :top
    return v1
.end method
# An element of a list: maybe a type variable, so not where overloads choose.
.method public static listed(Ljava/util/List;)V
    .registers 2
    const/4 v0, 0x0
    invoke-interface {p0, v0}, Ljava/util/List;->get(I)Ljava/lang/Object;
    move-result-object v0
    invoke-static {v0}, Lt/smali/Inl;->pick(Ljava/lang/Object;)V
    return-void
.end method
# The later operand written first: it goes in, the earlier one (written after it) not.
.method public static later(I)V
    .registers 3
    add-int/lit8 v1, p0, 0x1
    invoke-static {}, Lt/smali/Inl;->a()Ljava/lang/String;
    move-result-object v0
    invoke-static {v0, v1}, Lt/smali/Inl;->f(Ljava/lang/String;I)V
    return-void
.end method
.field w:J
.field static wa:[J
.method public static holder()Lt/smali/Inl;
    .registers 1
    const/4 v0, 0x0
    return-object v0
.end method
.method public static wide()J
    .registers 2
    const-wide/16 v0, 0x0
    return-wide v0
.end method
# A field set: the object before the value; wide values too.
.method public static sets()V
    .registers 4
    invoke-static {}, Lt/smali/Inl;->idx()I
    move-result v0
    invoke-static {}, Lt/smali/Inl;->holder()Lt/smali/Inl;
    move-result-object v1
    iput v0, v1, Lt/smali/Inl;->fld:I
    invoke-static {}, Lt/smali/Inl;->wide()J
    move-result-wide v0
    invoke-static {}, Lt/smali/Inl;->holder()Lt/smali/Inl;
    move-result-object v2
    iput-wide v0, v2, Lt/smali/Inl;->w:J
    invoke-static {}, Lt/smali/Inl;->wide()J
    move-result-wide v0
    sget-object v2, Lt/smali/Inl;->wa:[J
    invoke-static {}, Lt/smali/Inl;->idx()I
    move-result v3
    aput-wide v0, v2, v3
    return-void
.end method
# Values a type variable may stand for: not compared by reference.
.method public static same(Ljava/util/List;)Z
    .registers 3
    const/4 v0, 0x0
    invoke-interface {p0, v0}, Ljava/util/List;->get(I)Ljava/lang/Object;
    move-result-object v0
    const/4 v1, 0x1
    invoke-interface {p0, v1}, Ljava/util/List;->get(I)Ljava/lang/Object;
    move-result-object v1
    if-ne v0, v1, :n
    const/4 v0, 0x1
    return v0
    :n
    const/4 v0, 0x0
    return v0
.end method
.method public static wideRet()J
    .registers 2
    invoke-static {}, Lt/smali/Inl;->wide()J
    move-result-wide v0
    return-wide v0
.end method
.method public static pickE(Ljava/lang/Enum;)V
    .registers 1
    return-void
.end method
.method public static pickA([Ljava/lang/Object;)V
    .registers 1
    return-void
.end method
# Erased bounds: an enum by name, a list's array, a list's element tested.
.method public static erased(Ljava/lang/Class;Ljava/lang/String;Ljava/util/List;)Z
    .registers 5
    invoke-static {p0, p1}, Ljava/lang/Enum;->valueOf(Ljava/lang/Class;Ljava/lang/String;)Ljava/lang/Enum;
    move-result-object v0
    invoke-static {v0}, Lt/smali/Inl;->pickE(Ljava/lang/Enum;)V
    const/4 v0, 0x0
    new-array v0, v0, [Ljava/lang/Object;
    invoke-interface {p2, v0}, Ljava/util/List;->toArray([Ljava/lang/Object;)[Ljava/lang/Object;
    move-result-object v0
    invoke-static {v0}, Lt/smali/Inl;->pickA([Ljava/lang/Object;)V
    const/4 v0, 0x0
    invoke-interface {p2, v0}, Ljava/util/List;->get(I)Ljava/lang/Object;
    move-result-object v0
    instance-of v0, v0, Ljava/lang/String;
    return v0
.end method
.method public static pickN(Ljava/lang/Number;)V
    .registers 1
    return-void
.end method
# A polymorphic call's operands stay as written; a value cast to an erased bound goes in.
.method public static handle(Ljava/lang/invoke/MethodHandle;Ljava/util/List;)I
    .registers 4
    invoke-static {}, Lt/smali/Inl;->idx()I
    move-result v0
    invoke-polymorphic {p0, v0}, Ljava/lang/invoke/MethodHandle;->invokeExact([Ljava/lang/Object;)Ljava/lang/Object;, (I)I
    move-result v1
    const/4 v0, 0x0
    invoke-interface {p1, v0}, Ljava/util/List;->get(I)Ljava/lang/Object;
    move-result-object v0
    check-cast v0, Ljava/lang/Number;
    invoke-static {v0}, Lt/smali/Inl;->pickN(Ljava/lang/Number;)V
    return v1
.end method

# One operator chained: no brackets on its left.
.method public static sum3(III)I
    .registers 4
    add-int v0, p0, p1
    add-int v0, v0, p2
    return v0
.end method

# Booleans or-ed are a boolean.
.method public static ors(ZZZ)Z
    .registers 4
    or-int v0, p0, p1
    or-int v0, v0, p2
    return v0
.end method

# Comparisons tested against 0: the values compared (a NaN gives -1, the test holds).
.method public static fl(F)I
    .registers 3
    const/high16 v0, 0x3f800000
    cmpl-float v0, p0, v0
    if-ltz v0, :less
    const/4 v0, 0x1
    return v0
    :less
    const/4 v0, 0x0
    return v0
.end method

# A NaN gives 1: the test does not hold.
.method public static dg(D)I
    .registers 4
    const-wide/16 v0, 0x0
    cmpg-double v0, p0, v0
    if-ltz v0, :less
    const/4 v0, 0x1
    return v0
    :less
    const/4 v0, 0x0
    return v0
.end method

.method public static lg(JJ)I
    .registers 5
    cmp-long v0, p0, p2
    if-gtz v0, :more
    const/4 v0, 0x1
    return v0
    :more
    const/4 v0, 0x0
    return v0
.end method

# A boolean chosen by a test and returned: the test itself (as javac writes it).
.method public static gtb(F)Z
    .registers 2
    const/high16 v0, 0x40400000
    cmpl-float v0, p0, v0
    if-lez v0, :no
    const/4 v0, 0x1
    goto :end
    :no
    const/4 v0, 0x0
    :end
    return v0
.end method

.method public static eqb(II)Z
    .registers 3
    if-ne p0, p1, :no
    const/4 v0, 0x1
    goto :end
    :no
    const/4 v0, 0x0
    :end
    return v0
.end method

# A boolean flipped: `!z`.
.method public static notb(Z)Z
    .registers 2
    xor-int/lit8 v0, p0, 0x1
    return v0
.end method

# Nested tests with nothing between: one `&&`; a boolean tested: itself.
.method public static nest([II)V
    .registers 4
    if-ltz p1, :end
    array-length v0, p0
    if-ge p1, v0, :end
    aget v0, p0, p1
    add-int/lit8 v0, v0, 0x1
    aput v0, p0, p1
    :end
    return-void
.end method

.method public static flag([IZ)V
    .registers 4
    if-eqz p1, :end
    const/4 v0, 0x0
    const/4 v1, 0x1
    aput v1, p0, v0
    :end
    return-void
.end method

# An array made with its elements and returned: the array returned.
.method public static arr(I)[I
    .registers 4
    const/4 v0, 0x1
    add-int/lit8 v1, p0, 0x1
    const/4 v2, 0x2
    filled-new-array {v0, v1, v2}, [I
    move-result-object v0
    return-object v0
.end method

# A value named by debug information: kept in its variable.
.method public static named()I
    .registers 1
    invoke-static {}, Lt/smali/Inl;->idx()I
    move-result v0
    .local v0, "named":I
    return v0
.end method

# Named by debug information as a register is: kept, under that name.
.method public static same()I
    .registers 1
    invoke-static {}, Lt/smali/Inl;->idx()I
    move-result v0
    .local v0, "r0":I
    return v0
.end method

# Covered by a local of another type: kept (named by what writes it).
.method public static wider(Ljava/lang/String;)Ljava/lang/Object;
    .registers 2
    invoke-virtual {p0}, Ljava/lang/String;->trim()Ljava/lang/String;
    move-result-object v0
    .local v0, "o":Ljava/lang/Object;
    return-object v0
.end method

# Named again (its register restarted): kept too.
.method public static again([I)I
    .registers 2
    const/4 v0, 0x1
    .local v0, "count":I
    invoke-static {v0}, Lt/smali/Inl;->arr(I)[I
    .end local v0
    array-length v0, p0
    .restart local v0
    return v0
.end method
