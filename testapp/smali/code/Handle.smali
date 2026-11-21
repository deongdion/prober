# An enum method with a method type constant: left as it is (it may name anything).
.class public abstract enum Lt/smali/Handle;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Handle;
.field public static final enum TWO:Lt/smali/Handle;
.field private static final synthetic $VALUES:[Lt/smali/Handle;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Handle$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Handle$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Handle;->ONE:Lt/smali/Handle;
    new-instance v0, Lt/smali/Handle;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Handle;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Handle;->TWO:Lt/smali/Handle;
    sget-object v1, Lt/smali/Handle;->ONE:Lt/smali/Handle;
    filled-new-array {v1, v0}, [Lt/smali/Handle;
    move-result-object v0
    sput-object v0, Lt/smali/Handle;->$VALUES:[Lt/smali/Handle;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Handle$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Handle;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Handle;
    .registers 1
    sget-object v0, Lt/smali/Handle;->$VALUES:[Lt/smali/Handle;
    invoke-virtual {v0}, [Lt/smali/Handle;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Handle;
    return-object v0
.end method

.method static helper()Ljava/lang/String;
    .registers 1
    const-string v0, "h"
    return-object v0
.end method

.method public describe()Ljava/lang/String;
    .registers 2
    const-string v0, "plain"
    return-object v0
.end method

.method static kind()Ljava/lang/Object;
    .registers 1
    const-method-type v0, ()V
    return-object v0
.end method
