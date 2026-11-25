# `null` passed to an overloaded method (restructure mode): cast to the type of the one
# called, so Java picks it; to one without overloads of its arity, bare.
.class public Lt/smali/NullArg;
.super Ljava/lang/Object;

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public constructor <init>(Ljava/lang/String;)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public constructor <init>(Ljava/lang/Integer;)V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static m(Ljava/lang/String;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public static m(Ljava/lang/Integer;)I
    .registers 2
    const/4 v0, 0x2
    return v0
.end method

.method public static only(Ljava/lang/String;I)I
    .registers 3
    const/4 v0, 0x3
    return v0
.end method

.method public static only(Ljava/lang/String;)I
    .registers 2
    const/4 v0, 0x3
    return v0
.end method

.method public static calls()I
    .registers 3
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullArg;->m(Ljava/lang/Integer;)I
    move-result v1
    invoke-static {v0}, Lt/smali/NullArg;->only(Ljava/lang/String;)I
    move-result v2
    add-int/2addr v1, v2
    return v1
.end method

.method public static made()Ljava/lang/Object;
    .registers 2
    new-instance v0, Lt/smali/NullArg;
    const/4 v1, 0x0
    invoke-direct {v0, v1}, Lt/smali/NullArg;-><init>(Ljava/lang/String;)V
    return-object v0
.end method

.method public static pair(Ljava/lang/String;Ljava/lang/Integer;)I
    .registers 3
    const/4 v0, 0x4
    return v0
.end method

.method public static pair(Ljava/lang/String;Ljava/lang/String;)I
    .registers 3
    const/4 v0, 0x5
    return v0
.end method

# Only the `null` among the arguments is cast.
.method public static pairs(Ljava/lang/String;)I
    .registers 3
    const/4 v0, 0x0
    invoke-static {p0, v0}, Lt/smali/NullArg;->pair(Ljava/lang/String;Ljava/lang/Integer;)I
    move-result v1
    return v1
.end method

.method public static q(Ljava/lang/Object;)I
    .registers 2
    const/4 v0, 0x6
    return v0
.end method

.method public static q(Ljava/lang/String;)I
    .registers 2
    const/4 v0, 0x7
    return v0
.end method

# Cast to: an `Object` of the app's own method, a platform one's taking no type variable
# there (`remove(Object)` of `ArrayList<E>`, `append(String)`, a class with none, a type
# variable of the method's own: `<T> T[] toArray(T[])`).
.method public static objects(Ljava/util/ArrayList;Ljava/lang/StringBuilder;Ljava/io/File;)I
    .registers 6
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullArg;->q(Ljava/lang/Object;)I
    move-result v1
    invoke-virtual {p0, v0}, Ljava/util/ArrayList;->remove(Ljava/lang/Object;)Z
    invoke-virtual {p1, v0}, Ljava/lang/StringBuilder;->append(Ljava/lang/String;)Ljava/lang/StringBuilder;
    invoke-virtual {p2, v0}, Ljava/io/File;->listFiles(Ljava/io/FileFilter;)[Ljava/io/File;
    invoke-virtual {p0, v0}, Ljava/util/ArrayList;->toArray([Ljava/lang/Object;)[Ljava/lang/Object;
    return v1
.end method

# A platform method's own type variable another parameter names too
# (`<E extends Enum<E>> of(E, E...)`): bare.
.method public static enumSet([Ljava/lang/Enum;)Ljava/util/EnumSet;
    .registers 2
    const/4 v0, 0x0
    invoke-static {v0, p0}, Ljava/util/EnumSet;->of(Ljava/lang/Enum;[Ljava/lang/Enum;)Ljava/util/EnumSet;
    move-result-object v0
    return-object v0
.end method

# A platform method taking a type variable (bounded by `Enum`) there: bare.
.method public static enums(Ljava/util/EnumMap;)V
    .registers 3
    const/4 v0, 0x0
    const-string v1, "x"
    invoke-virtual {p0, v0, v1}, Ljava/util/EnumMap;->put(Ljava/lang/Enum;Ljava/lang/Object;)Ljava/lang/Object;
    return-void
.end method

# Named with a keyword, so written under another name: its overloads still counted.
.method public static do(Ljava/lang/String;)I
    .registers 2
    const/4 v0, 0x5
    return v0
.end method

.method public static do(Ljava/lang/Integer;)I
    .registers 2
    const/4 v0, 0x6
    return v0
.end method

.method public static renamed()I
    .registers 2
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullArg;->do(Ljava/lang/String;)I
    move-result v1
    return v1
.end method

# Valid, and the name the keyword ones would be given: they take another.
.method public static mdo(Ljava/lang/Long;)I
    .registers 2
    const/4 v0, 0x4
    return v0
.end method

.method public static valid()I
    .registers 2
    const/4 v0, 0x0
    invoke-static {v0}, Lt/smali/NullArg;->mdo(Ljava/lang/Long;)I
    move-result v1
    return v1
.end method

# Cleaned to the name the keyword ones are given too: yet another.
.method public static m-do(Ljava/lang/Short;)I
    .registers 2
    const/4 v0, 0x3
    return v0
.end method

# A keyword name before one a mapping names as its cleaned form: it takes another.
.method public static for(Ljava/lang/String;)I
    .registers 2
    const/4 v0, 0x2
    return v0
.end method

.method public static z(Ljava/lang/Character;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

# Mapped to the name of a valid one of the same parameters (so suffixed), next to a
# valid one of that suffixed name: each name of one dex name.
.method public static y(Ljava/lang/Long;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

.method public static mdo_1(Ljava/lang/Byte;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method

# Mapped, after it, to the name the one before would be suffixed to: that one takes another.
.method public static zz(Ljava/lang/Float;)I
    .registers 2
    const/4 v0, 0x1
    return v0
.end method
