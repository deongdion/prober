# A constant written by another class: left as it is.
.class public abstract enum Lt/smali/Set;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Set;
.field public static final enum TWO:Lt/smali/Set;
.field private static final synthetic $VALUES:[Lt/smali/Set;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Set$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Set$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Set;->ONE:Lt/smali/Set;
    new-instance v0, Lt/smali/Set;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Set;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Set;->TWO:Lt/smali/Set;
    sget-object v1, Lt/smali/Set;->ONE:Lt/smali/Set;
    filled-new-array {v1, v0}, [Lt/smali/Set;
    move-result-object v0
    sput-object v0, Lt/smali/Set;->$VALUES:[Lt/smali/Set;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Set$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Set;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Set;
    .registers 1
    sget-object v0, Lt/smali/Set;->$VALUES:[Lt/smali/Set;
    invoke-virtual {v0}, [Lt/smali/Set;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Set;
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
